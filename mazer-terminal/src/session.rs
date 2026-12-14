//! One shell (or program) running on a pseudo-terminal, and the screen state
//! alacritty's parser keeps for it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use alacritty_terminal::event::{Event, EventListener, Notify, OnResize, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{self, Term};
use alacritty_terminal::tty;
use eframe::egui;

/// Passes the parser's events to the UI thread and wakes it up.
#[derive(Clone)]
pub struct Proxy {
    tx: Sender<Event>,
    ctx: egui::Context,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        // The receiver only goes away while the window is closing.
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }
}

/// The grid size, in cells, plus the cell size in pixels for programs that
/// ask (`TIOCGWINSZ`, `CSI 14 t`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GridSize {
    pub columns: usize,
    pub lines: usize,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }
    fn screen_lines(&self) -> usize {
        self.lines
    }
    fn columns(&self) -> usize {
        self.columns
    }
}

impl From<GridSize> for WindowSize {
    fn from(s: GridSize) -> Self {
        Self {
            num_lines: u16::try_from(s.lines).unwrap_or(u16::MAX),
            num_cols: u16::try_from(s.columns).unwrap_or(u16::MAX),
            cell_width: s.cell_width,
            cell_height: s.cell_height,
        }
    }
}

/// What to run: the user's login shell unless `program` is given.
#[derive(Debug, Clone)]
pub struct Launch {
    pub program: Option<(String, Vec<String>)>,
    pub cwd: Option<PathBuf>,
    /// Lines of history kept. Each costs 24 bytes per column whether or not
    /// it is full, so 10 000 lines at 120 columns is about 29 MB.
    pub scrollback: usize,
}

pub const DEFAULT_SCROLLBACK: usize = 10_000;

pub struct Session {
    pub term: Arc<FairMutex<Term<Proxy>>>,
    notifier: Notifier,
    events: Receiver<Event>,
    pub size: GridSize,
}

/// What the UI should do after `Session::drain_events`.
#[derive(Default)]
pub struct Outcome {
    pub title: Option<String>,
    pub copy: Option<String>,
    pub exited: bool,
}

impl Session {
    pub fn spawn(launch: Launch, size: GridSize, ctx: egui::Context) -> std::io::Result<Self> {
        let mut env = HashMap::new();
        env.insert("TERM".to_owned(), terminfo().to_owned());
        env.insert("COLORTERM".to_owned(), "truecolor".to_owned());
        env.insert("TERM_PROGRAM".to_owned(), "mazer-terminal".to_owned());
        env.insert("TERM_PROGRAM_VERSION".to_owned(), env!("CARGO_PKG_VERSION").to_owned());
        // Tells programs, and Claude Code hooks, that `(show …)` on screen is
        // drawn as an equation here. Unset it for a session to opt out.
        env.insert("MAZER_TERMINAL".to_owned(), env!("CARGO_PKG_VERSION").to_owned());
        let options = tty::Options {
            shell: launch.program.map(|(p, args)| tty::Shell::new(p, args)),
            working_directory: launch.cwd,
            drain_on_exit: false,
            env,
        };
        let pty = tty::new(&options, size.into(), 0)?;

        let (tx, events) = mpsc::channel();
        let proxy = Proxy { tx, ctx };
        let config = term::Config { scrolling_history: launch.scrollback, ..term::Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, proxy.clone())));
        let event_loop = EventLoop::new(Arc::clone(&term), proxy, pty, false, false)?;
        let notifier = Notifier(event_loop.channel());
        event_loop.spawn();
        Ok(Self { term, notifier, events, size })
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        self.notifier.notify(bytes);
    }

    pub fn resize(&mut self, size: GridSize) {
        if size == self.size || size.columns == 0 || size.lines == 0 {
            return;
        }
        self.size = size;
        self.notifier.on_resize(size.into());
        self.term.lock().resize(size);
    }

    /// Answer the parser's requests and collect what the window must do.
    pub fn drain_events(&self) -> Outcome {
        let mut out = Outcome::default();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::PtyWrite(text) => self.write(text.into_bytes()),
                Event::Title(title) => out.title = Some(title),
                Event::ResetTitle => out.title = Some(crate::TITLE.to_owned()),
                Event::ClipboardStore(_, text) => out.copy = Some(text),
                Event::ColorRequest(index, format) => {
                    let rgb = crate::palette::lookup(self.term.lock().colors(), index);
                    self.write(format(rgb).into_bytes());
                }
                Event::TextAreaSizeRequest(format) => {
                    self.write(format(self.size.into()).into_bytes());
                }
                Event::ChildExit(_) | Event::Exit => out.exited = true,
                // Pasting from the clipboard on a program's request (OSC 52
                // read) stays off, as it is in most terminals.
                Event::ClipboardLoad(..)
                | Event::MouseCursorDirty
                | Event::CursorBlinkingChange
                | Event::Wakeup
                | Event::Bell => {}
            }
        }
        out
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

/// `alacritty` when its terminfo entry is installed (the parser is
/// alacritty's, so it describes us exactly), else `xterm-256color`.
fn terminfo() -> &'static str {
    let found = std::process::Command::new("infocmp")
        .arg("alacritty")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if found { "alacritty" } else { "xterm-256color" }
}
