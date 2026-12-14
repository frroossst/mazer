//! mazer-terminal: a terminal emulator, built on alacritty's parser and egui,
//! that will draw mazer equations in place of their source.
//!
//! This first step is only the terminal: it runs your shell and should be
//! usable for everyday work, Claude Code included.

mod bridge;
mod debug;
mod fonts;
mod input;
mod overlay;
mod palette;
mod scan;
mod session;
mod typeset;
mod view;

use std::path::PathBuf;

use alacritty_terminal::term::TermMode;
use eframe::egui::{self, Key};

use session::{Launch, Session};
use view::{Layout, Metrics, Mouse};

pub const TITLE: &str = "mazer-terminal";
const FONT_SIZE: f32 = 13.0;

/// Variables a parent terminal sets that would make programs think they run
/// inside it.
const FOREIGN_ENV: [&str; 9] = [
    "VTE_VERSION",
    "GNOME_TERMINAL_SCREEN",
    "GNOME_TERMINAL_SERVICE",
    "KONSOLE_VERSION",
    "KONSOLE_DBUS_SESSION",
    "KITTY_WINDOW_ID",
    "WEZTERM_PANE",
    "ALACRITTY_SOCKET",
    "ALACRITTY_LOG",
];

const USAGE: &str = "usage: mazer-terminal [--cwd DIR] [--font FAMILY] [--font-size N] [--scrollback LINES] [-e PROGRAM [ARGS...]]

Runs your login shell, or PROGRAM, in a new terminal window.
The font defaults to GeistMono Nerd Font Mono at 13; FAMILY is a fontconfig
family name, as `fc-list : family` prints it. Scrollback defaults to 10000
lines; each 10000 lines costs about 29 MB at 120 columns.

Keys: Ctrl+Shift+C copy, Ctrl+Shift+V paste, Shift+PageUp/PageDown scroll,
      Ctrl+Plus / Ctrl+Minus / Ctrl+0 zoom, Ctrl+Shift+M equations on/off.

Text written as `(show EXPR)`, mazer's own syntax, is drawn as an equation:
displayed when alone on its line, inline otherwise. Hover to see it larger.";

struct Args {
    launch: Launch,
    font: String,
    font_size: f32,
}

fn parse_args() -> Result<Args, String> {
    let mut launch = Launch { program: None, cwd: None, scrollback: session::DEFAULT_SCROLLBACK };
    let mut font = fonts::DEFAULT_FAMILY.to_owned();
    let mut font_size = FONT_SIZE;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Err(USAGE.to_owned()),
            "--scrollback" => {
                let n = args.next().ok_or("--scrollback needs a number of lines")?;
                launch.scrollback =
                    n.parse().map_err(|_| format!("--scrollback: `{n}` is not a number of lines"))?;
            }
            "--cwd" => {
                let dir = args.next().ok_or("--cwd needs a directory")?;
                launch.cwd = Some(PathBuf::from(dir));
            }
            "--font" => font = args.next().ok_or("--font needs a family name")?,
            "--font-size" => {
                let n = args.next().ok_or("--font-size needs a number")?;
                font_size = n
                    .parse::<f32>()
                    .ok()
                    .filter(|n| (4.0..=72.0).contains(n))
                    .ok_or_else(|| format!("--font-size: `{n}` is not a size from 4 to 72"))?;
            }
            "-e" => {
                let program = args.next().ok_or("-e needs a program")?;
                launch.program = Some((program, args.by_ref().collect()));
            }
            other => return Err(format!("unknown argument `{other}`\n\n{USAGE}")),
        }
    }
    Ok(Args { launch, font, font_size })
}

fn main() -> eframe::Result {
    let args = match parse_args() {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    for name in FOREIGN_ENV {
        // SAFETY: no other thread exists yet.
        unsafe { std::env::remove_var(name) };
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_app_id("mazer-terminal")
            .with_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(|cc| {
            fonts::install(&cc.egui_ctx, &args.font);
            Ok(Box::new(App::new(args.launch, args.font_size)))
        }),
    )
}

struct App {
    launch: Option<Launch>,
    equations: Option<overlay::Equations>,
    /// The rows as drawn last frame, for mapping the mouse.
    layout: Option<Layout>,
    session: Option<Session>,
    error: Option<String>,
    mouse: Mouse,
    focused: bool,
    /// Set when Ctrl+V reached us as a paste; see `keyboard`.
    ctrl_v_seen: bool,
    font_size: f32,
}

impl App {
    fn new(launch: Launch, font_size: f32) -> Self {
        Self {
            launch: Some(launch),
            equations: None,
            layout: None,
            session: None,
            error: None,
            mouse: Mouse::default(),
            focused: true,
            ctrl_v_seen: false,
            font_size,
        }
    }

    fn keyboard(&mut self, ctx: &egui::Context, session: &Session) {
        let (events, modifiers) = ctx.input(|i| (i.events.clone(), i.modifiers));
        let mode = *session.term.lock().mode();
        let send = |bytes: Vec<u8>| {
            view::on_input(session);
            session.write(bytes);
        };

        for event in events {
            match event {
                egui::Event::Text(text) if !modifiers.ctrl => send(input::encode_text(&text, modifiers)),
                egui::Event::Ime(egui::ImeEvent::Commit(text)) => send(text.into_bytes()),
                egui::Event::Key { key, pressed: true, modifiers: m, .. } => {
                    let zoom = matches!(key, Key::Plus | Key::Equals | Key::Minus | Key::Num0);
                    if m.ctrl && zoom {
                        continue; // egui's own zoom handles these
                    }
                    if m.ctrl && m.shift && key == Key::M {
                        if let Some(eq) = self.equations.as_mut() {
                            eq.enabled = !eq.enabled;
                        }
                        continue;
                    }
                    if m.shift && !m.ctrl && matches!(key, Key::PageUp | Key::PageDown) {
                        view::scroll_page(session, key == Key::PageUp);
                        continue;
                    }
                    if let Some(bytes) = input::encode_key(key, m, mode) {
                        send(bytes);
                    }
                }
                // egui turns Ctrl+V into a paste only when the clipboard holds
                // text, and drops the key otherwise. Claude Code reads an image
                // from the clipboard on Ctrl+V, so the release stands in for
                // the press egui swallowed.
                egui::Event::Key { key: Key::V, pressed: false, modifiers: m, .. }
                    if m.ctrl && !m.shift =>
                {
                    if !std::mem::take(&mut self.ctrl_v_seen) {
                        send(vec![0x16]);
                    }
                }
                egui::Event::Copy if modifiers.shift => {
                    if let Some(text) = view::selected_text(session) {
                        ctx.copy_text(text);
                    }
                }
                egui::Event::Copy => send(vec![0x03]),
                egui::Event::Cut => send(vec![0x18]),
                egui::Event::Paste(text) if modifiers.shift => send(input::encode_paste(&text, mode)),
                egui::Event::Paste(_) => {
                    self.ctrl_v_seen = true;
                    send(vec![0x16]);
                }
                egui::Event::WindowFocused(focused) => {
                    self.focused = focused;
                    if mode.contains(TermMode::FOCUS_IN_OUT) {
                        session.write(if focused { b"\x1b[I".as_slice() } else { b"\x1b[O" });
                    }
                }
                _ => {}
            }
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::from(palette::to_color32(palette::BACKGROUND)).to_array()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let _timer = debug::FrameTimer::start();
        let metrics = Metrics::measure(ctx, self.font_size);
        let frame = egui::Frame::NONE.fill(palette::to_color32(palette::BACKGROUND));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            let rect = ui.max_rect();
            let size = metrics.grid_size(rect, ctx.pixels_per_point());

            if let Some(launch) = self.launch.take() {
                match Session::spawn(launch, size, ctx.clone()) {
                    Ok(session) => self.session = Some(session),
                    Err(e) => self.error = Some(format!("could not start the shell: {e}")),
                }
            }
            if let Some(error) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
                return;
            }
            let Some(mut session) = self.session.take() else { return };

            session.resize(size);
            let outcome = session.drain_events();
            if let Some(title) = outcome.title {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
            }
            if let Some(text) = outcome.copy {
                ctx.copy_text(text);
            }
            if outcome.exited {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }

            self.keyboard(ctx, &session);
            // The mouse maps positions through the rows as last drawn.
            let last_layout = self
                .layout
                .take()
                .unwrap_or_else(|| Layout::uniform(rect, metrics.cell, size.lines));
            self.mouse.handle(ctx, rect, &last_layout, &session);

            let snap = view::snapshot(&session);
            let equations = self.equations.get_or_insert_with(|| overlay::Equations::new(ctx));
            let plans = equations.plan(ui, metrics, &snap);
            let heights = overlay::row_heights(&plans, size.lines, metrics.cell.y);
            let runs = overlay::runs(&plans);
            let layout = Layout::new(rect, metrics.cell, size.lines, &heights, snap.last_used_line(), &runs);
            view::paint(ui.painter(), rect, &layout, metrics, &snap, self.focused);
            equations.draw(ui, rect, &layout, snap.columns, metrics, &plans);

            let cursor = view::cursor_rect(&layout, &snap);
            self.layout = Some(layout);
            ctx.output_mut(|o| o.ime = Some(egui::output::IMEOutput { rect, cursor_rect: cursor }));
            self.session = Some(session);
        });
    }
}
