//! Drawing the grid, and the mouse: selection, scrolling and mouse reports.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::CursorShape;
use eframe::egui::{
    self, Color32, FontFamily, FontId, Modifiers, MouseWheelUnit, PointerButton, Pos2, Rect,
    Shape, Stroke, Vec2,
};

use crate::palette;
use crate::session::{GridSize, Session};

const SELECTION_BG: Color32 = Color32::from_rgb(0x44, 0x55, 0x6a);
const WHEEL_LINES: f32 = 3.0;
const MULTI_CLICK_SECS: f64 = 0.4;

/// Cell size in points, rounded to whole physical pixels so every column
/// starts on a pixel boundary.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub cell: Vec2,
    pub font_size: f32,
}

impl Metrics {
    pub fn measure(ctx: &egui::Context, font_size: f32) -> Self {
        let font = FontId::new(font_size, FontFamily::Name(crate::fonts::REGULAR.into()));
        let (w, h) = ctx.fonts(|f| (f.glyph_width(&font, 'M'), f.row_height(&font)));
        let ppp = ctx.pixels_per_point();
        let snap = |v: f32| ((v * ppp).round().max(1.0)) / ppp;
        Self { cell: Vec2::new(snap(w), snap(h)), font_size }
    }

    pub fn grid_size(&self, rect: Rect, ppp: f32) -> GridSize {
        let to_px = |v: f32| {
            // A cell is at most a few hundred pixels; the cast cannot truncate.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let px = (v * ppp).round() as u16;
            px
        };
        GridSize {
            columns: cells_in(rect.width(), self.cell.x),
            lines: cells_in(rect.height(), self.cell.y),
            cell_width: to_px(self.cell.x),
            cell_height: to_px(self.cell.y),
        }
    }
}

/// How many whole cells of `cell` fit in `length`.
fn cells_in(length: f32, cell: f32) -> usize {
    // Bounded by the window size in cells; never negative.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (length / cell).floor().max(0.0) as usize;
    n
}

#[allow(clippy::cast_precision_loss)]
pub const fn to_f32(n: usize) -> f32 {
    n as f32
}

/// Where each screen row is drawn. Rows are one cell tall unless an
/// equation in them needs more, and then the rows below move down. Blank
/// rows at the bottom go below the window's edge first; when that is not
/// enough, the lowest row in use (usually the prompt and cursor) stays in
/// view and the top rows go above the window's edge.
///
/// Within a row, the cells of an inline equation's source are squeezed (or
/// stretched) into the width of its picture, and the text after it moves
/// along, so no gap is left where the longer source was.
#[derive(Clone, Debug)]
pub struct Layout {
    left: f32,
    pub cell: Vec2,
    /// The top of each row, then the bottom of the last.
    tops: Vec<f32>,
    /// Per row: (first column, last column, width in points) of each run of
    /// cells drawn at a width other than their own, left to right.
    runs: Vec<Vec<(usize, usize, f32)>>,
}

/// A run of cells `first..=last` on `line` drawn `width` points wide.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    pub line: usize,
    pub first: usize,
    pub last: usize,
    pub width: f32,
}

impl Layout {
    /// `heights[line]` is the row's height (rows beyond it are one cell);
    /// row `keep` must stay in view; `runs` must not overlap.
    pub fn new(rect: Rect, cell: Vec2, lines: usize, heights: &[f32], keep: usize, runs: &[Run]) -> Self {
        let height = |l: usize| heights.get(l).copied().unwrap_or(cell.y).max(cell.y);
        let through_keep: f32 = (0..=keep.min(lines.saturating_sub(1))).map(height).sum();
        let mut y = rect.min.y - (through_keep - rect.height()).max(0.0);
        let mut tops = Vec::with_capacity(lines + 1);
        for l in 0..lines {
            tops.push(y);
            y += height(l);
        }
        tops.push(y);
        let mut by_row = vec![Vec::new(); lines];
        for r in runs {
            if let Some(row) = by_row.get_mut(r.line) {
                row.push((r.first, r.last, r.width));
            }
        }
        for row in &mut by_row {
            row.sort_by_key(|&(first, _, _)| first);
        }
        Self { left: rect.min.x, cell, tops, runs: by_row }
    }

    pub fn uniform(rect: Rect, cell: Vec2, lines: usize) -> Self {
        Self::new(rect, cell, lines, &[], 0, &[])
    }

    pub const fn lines(&self) -> usize {
        self.tops.len().saturating_sub(1)
    }

    /// The left edge of column `col` on `line`.
    pub fn x(&self, line: usize, col: usize) -> f32 {
        let mut x = self.cell.x.mul_add(to_f32(col), self.left);
        for &(first, last, width) in self.runs.get(line).map_or(&[][..], Vec::as_slice) {
            let natural = self.cell.x * to_f32(last + 1 - first);
            if col > last {
                x += width - natural;
            } else if col >= first {
                let into = to_f32(col - first);
                x = into.mul_add(width / to_f32(last + 1 - first) - self.cell.x, x);
            }
        }
        x
    }

    /// Whether (`line`, `col`) is under an equation, so not drawn as text.
    pub fn is_covered(&self, line: usize, col: usize) -> bool {
        self.runs.get(line).is_some_and(|row| row.iter().any(|&(f, l, _)| (f..=l).contains(&col)))
    }

    /// The full height of rows `first..=last`.
    pub fn rows(&self, first: usize, last: usize) -> (f32, f32) {
        let top = self.tops.get(first).copied().unwrap_or(0.0);
        let bottom = self.tops.get(last + 1).copied().unwrap_or(top + self.cell.y);
        (top, bottom)
    }

    /// The top of the text in a row: centred in it when the row is taller.
    pub fn text_top(&self, line: usize) -> f32 {
        let (top, bottom) = self.rows(line, line);
        top + (bottom - top - self.cell.y) / 2.0
    }

    /// The text-height rect of `width` cells from (`line`, `col`).
    pub fn cell_rect(&self, line: usize, col: usize, width: usize) -> Rect {
        let (left, right) = (self.x(line, col), self.x(line, col + width));
        Rect::from_x_y_ranges(left..=right, self.text_top(line)..=self.text_top(line) + self.cell.y)
    }

    /// The viewport cell under `pos`, and which half of it.
    fn cell_at(&self, pos: Pos2, size: GridSize) -> (usize, usize, Side) {
        let line = self.tops.iter().skip(1).position(|&bottom| pos.y < bottom).unwrap_or_else(|| self.lines());
        let line = line.min(size.lines.saturating_sub(1));
        let last = size.columns.saturating_sub(1);
        let col = (0..last).find(|&c| pos.x < self.x(line, c + 1)).unwrap_or(last);
        let (left, right) = (self.x(line, col), self.x(line, col + 1));
        (line, col, if pos.x - left > (right - left) / 2.0 { Side::Right } else { Side::Left })
    }
}

fn font(size: f32, flags: Flags) -> FontId {
    let name = match (flags.contains(Flags::BOLD), flags.contains(Flags::ITALIC)) {
        (false, false) => crate::fonts::REGULAR,
        (true, false) => crate::fonts::BOLD,
        (false, true) => crate::fonts::ITALIC,
        (true, true) => crate::fonts::BOLD_ITALIC,
    };
    FontId::new(size, FontFamily::Name(name.into()))
}

/// One visible cell, its colours resolved, copied out of the terminal so
/// the lock is not held while drawing.
pub struct Drawn {
    pub line: usize,
    pub col: usize,
    pub c: char,
    zerowidth: Option<Vec<char>>,
    pub flags: Flags,
    fg: Color32,
    pub bg: Color32,
    underline: Color32,
    pub selected: bool,
}

/// The visible screen, copied out of the terminal once per frame.
pub struct Snapshot {
    /// Row-major, `columns` cells per line.
    pub cells: Vec<Drawn>,
    pub columns: usize,
    pub cursor: Option<(usize, usize, CursorShape)>,
    pub default_bg: Color32,
    cursor_color: Color32,
}

impl Snapshot {
    pub fn at(&self, line: usize, col: usize) -> Option<&Drawn> {
        self.cells.get(line * self.columns + col).filter(|d| d.line == line && d.col == col)
    }

    /// The lowest row with anything on it, or the cursor's if lower.
    pub fn last_used_line(&self) -> usize {
        let used = self
            .cells
            .iter()
            .rev()
            .find(|d| d.c != ' ' || d.bg != self.default_bg)
            .map_or(0, |d| d.line);
        used.max(self.cursor.map_or(0, |(l, _, _)| l))
    }

    /// The rows as text for `scan`, wide-character spacers left out.
    pub fn rows(&self) -> Vec<crate::scan::Row> {
        self.cells
            .chunks(self.columns.max(1))
            .map(|row| crate::scan::Row {
                chars: row
                    .iter()
                    .filter(|d| !d.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER))
                    .map(|d| (d.col, d.c))
                    .collect(),
                wraps: row.last().is_some_and(|d| d.flags.contains(Flags::WRAPLINE)),
            })
            .collect()
    }
}

pub fn snapshot(session: &Session) -> Snapshot {
    let term = session.term.lock();
    let content = term.renderable_content();
    let colors = content.colors;
    let offset = i32::try_from(content.display_offset).unwrap_or(0);
    let viewport_line = |line: i32| usize::try_from(line + offset).ok();
    let cursor = match content.cursor.shape {
        CursorShape::Hidden => None,
        shape => viewport_line(content.cursor.point.line.0)
            .map(|l| (l, content.cursor.point.column.0, shape)),
    };
    let selection = content.selection;
    let default_bg = palette::to_color32(palette::lookup(colors, 257));
    let cursor_color = palette::to_color32(palette::lookup(colors, 258));

    let mut cells = Vec::with_capacity(session.size.columns * session.size.lines);
    for indexed in content.display_iter {
        let Some(line) = viewport_line(indexed.point.line.0) else { continue };
        let cell = &*indexed;
        let flags = cell.flags;
        let mut fg = palette::to_color32(palette::foreground(colors, cell.fg, flags));
        let mut bg = palette::to_color32(palette::background(colors, cell.bg));
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        let selected = selection.is_some_and(|s| s.contains(indexed.point));
        if selected {
            bg = SELECTION_BG;
        }
        let underline = cell
            .underline_color()
            .map_or(fg, |c| palette::to_color32(palette::foreground(colors, c, Flags::empty())));
        cells.push(Drawn {
            line,
            col: indexed.point.column.0,
            c: cell.c,
            zerowidth: cell.zerowidth().map(<[char]>::to_vec),
            flags,
            fg,
            bg,
            underline,
            selected,
        });
    }
    drop(term);

    Snapshot { cells, columns: session.size.columns, cursor, default_bg, cursor_color }
}

/// Paint the visible part of the grid into `rect`.
pub fn paint(painter: &egui::Painter, rect: Rect, layout: &Layout, metrics: Metrics, snap: &Snapshot, focused: bool) {
    let cell = layout.cell;
    let mut backgrounds = vec![Shape::rect_filled(rect, 0.0, snap.default_bg)];
    let mut glyphs = Vec::new();

    for d in &snap.cells {
        let wide = usize::from(d.flags.contains(Flags::WIDE_CHAR)) + 1;
        let cell_rect = layout.cell_rect(d.line, d.col, wide);
        let (x, y, width) = (cell_rect.min.x, cell_rect.min.y, cell_rect.width());
        let (row_top, row_bottom) = layout.rows(d.line, d.line);
        let row_rect = Rect::from_x_y_ranges(x..=x + width, row_top..=row_bottom);

        let (mut fg, mut bg) = (d.fg, d.bg);
        let cursor_shape = snap.cursor.filter(|&(l, c, _)| (l, c) == (d.line, d.col)).map(|c| c.2);
        if focused && cursor_shape == Some(CursorShape::Block) {
            bg = snap.cursor_color;
            fg = snap.default_bg;
        }
        if bg != snap.default_bg {
            // The cursor is text height; any other background fills its row.
            let area = if cursor_shape.is_some() { cell_rect } else { row_rect };
            backgrounds.push(Shape::rect_filled(area, 0.0, bg));
        }
        if let Some(shape) = cursor_shape {
            push_cursor(&mut glyphs, cell_rect, shape, focused, snap.cursor_color);
        }
        if d.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            || layout.is_covered(d.line, d.col)
        {
            continue;
        }

        if d.c != ' ' && d.c != '\t' && !d.flags.contains(Flags::HIDDEN) {
            let mut text = String::from(d.c);
            if let Some(extra) = &d.zerowidth {
                text.extend(extra);
            }
            let galley = painter.layout_no_wrap(text, font(metrics.font_size, d.flags), fg);
            // Centre the glyph in its cell, which also centres a fallback
            // glyph wider or narrower than the main font's.
            let gx = cell_rect.center().x - galley.size().x / 2.0;
            glyphs.push(Shape::galley(Pos2::new(gx, y), galley, fg));
        }

        if d.flags.intersects(Flags::ALL_UNDERLINES) {
            let uy = y + cell.y - 1.5;
            glyphs.push(Shape::line_segment(
                [Pos2::new(x, uy), Pos2::new(x + width, uy)],
                Stroke::new(1.0_f32, d.underline),
            ));
        }
        if d.flags.contains(Flags::STRIKEOUT) {
            let sy = cell.y.mul_add(0.55, y);
            glyphs.push(Shape::line_segment(
                [Pos2::new(x, sy), Pos2::new(x + width, sy)],
                Stroke::new(1.0_f32, fg),
            ));
        }
    }

    painter.extend(backgrounds);
    painter.extend(glyphs);
}

fn push_cursor(out: &mut Vec<Shape>, r: Rect, shape: CursorShape, focused: bool, color: Color32) {
    let thin = 2.0;
    match shape {
        CursorShape::Block if focused => {} // drawn as the cell's background
        CursorShape::Block | CursorShape::HollowBlock => {
            out.push(Shape::rect_stroke(
                r.shrink(0.5),
                0.0,
                Stroke::new(1.0_f32, color),
                egui::StrokeKind::Inside,
            ));
        }
        CursorShape::Underline => out.push(Shape::rect_filled(
            Rect::from_min_max(Pos2::new(r.min.x, r.max.y - thin), r.max),
            0.0,
            color,
        )),
        CursorShape::Beam => out.push(Shape::rect_filled(
            Rect::from_min_max(r.min, Pos2::new(r.min.x + thin, r.max.y)),
            0.0,
            color,
        )),
        CursorShape::Hidden => {}
    }
}

/// Mouse state kept between frames.
#[derive(Default)]
pub struct Mouse {
    held: Option<PointerButton>,
    last_click: Option<(f64, (usize, usize), u8)>,
    scroll_points: f32,
    last_cell: Option<(usize, usize)>,
}

impl Mouse {
    /// Handle this frame's pointer events over `rect`.
    pub fn handle(
        &mut self,
        ctx: &egui::Context,
        rect: Rect,
        layout: &Layout,
        session: &Session,
    ) {
        let (events, time) = ctx.input(|i| (i.events.clone(), i.time));
        for event in events {
            match event {
                egui::Event::PointerButton { pos, button, pressed, modifiers }
                    if rect.contains(pos) || !pressed =>
                {
                    self.button(layout, session, (pos, button, pressed, modifiers), time);
                }
                egui::Event::PointerMoved(pos) => {
                    let modifiers = ctx.input(|i| i.modifiers);
                    self.moved(layout, session, pos, modifiers);
                }
                egui::Event::MouseWheel { unit, delta, modifiers } => {
                    let pos = ctx.input(|i| i.pointer.hover_pos());
                    if pos.is_some_and(|p| rect.contains(p)) {
                        self.wheel(layout, session, (unit, delta, modifiers), pos);
                    }
                }
                _ => {}
            }
        }
    }

    fn reporting(session: &Session, modifiers: Modifiers) -> bool {
        // Shift bypasses reporting so text can still be selected, as in xterm.
        session.term.lock().mode().intersects(TermMode::MOUSE_MODE) && !modifiers.shift
    }

    fn button(
        &mut self,
        layout: &Layout,
        session: &Session,
        (pos, button, pressed, modifiers): (Pos2, PointerButton, bool, Modifiers),
        time: f64,
    ) {
        let (line, col, side) = layout.cell_at(pos, session.size);
        self.held = if pressed { Some(button) } else { None };
        if Self::reporting(session, modifiers) {
            let code = match button {
                PointerButton::Primary => 0,
                PointerButton::Middle => 1,
                PointerButton::Secondary => 2,
                _ => return,
            };
            report(session, code, modifiers, (line, col), pressed);
            return;
        }
        if button != PointerButton::Primary || !pressed {
            return;
        }

        let clicks = match self.last_click {
            Some((t, cell, n)) if time - t < MULTI_CLICK_SECS && cell == (line, col) => n % 3 + 1,
            _ => 1,
        };
        self.last_click = Some((time, (line, col), clicks));
        let ty = match clicks {
            2 => SelectionType::Semantic,
            3 => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        let mut term = session.term.lock();
        let point = viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)));
        term.selection = Some(Selection::new(ty, point, side));
    }

    fn moved(
        &mut self,
        layout: &Layout,
        session: &Session,
        pos: Pos2,
        modifiers: Modifiers,
    ) {
        let (line, col, side) = layout.cell_at(pos, session.size);
        let changed_cell = self.last_cell != Some((line, col));
        self.last_cell = Some((line, col));

        if Self::reporting(session, modifiers) {
            let mode = *session.term.lock().mode();
            let code = match self.held {
                Some(PointerButton::Primary) => 32,
                Some(PointerButton::Middle) => 33,
                Some(PointerButton::Secondary) => 34,
                _ if mode.contains(TermMode::MOUSE_MOTION) => 35,
                _ => return,
            };
            let wants = mode.contains(TermMode::MOUSE_MOTION)
                || (mode.contains(TermMode::MOUSE_DRAG) && self.held.is_some());
            if wants && changed_cell {
                report(session, code, modifiers, (line, col), true);
            }
            return;
        }

        if self.held == Some(PointerButton::Primary) {
            let mut term = session.term.lock();
            let point =
                viewport_to_point(term.grid().display_offset(), Point::new(line, Column(col)));
            if let Some(selection) = term.selection.as_mut() {
                selection.update(point, side);
            }
        }
    }

    fn wheel(
        &mut self,
        layout: &Layout,
        session: &Session,
        (unit, delta, modifiers): (MouseWheelUnit, Vec2, Modifiers),
        pos: Option<Pos2>,
    ) {
        let lines = match unit {
            MouseWheelUnit::Line => delta.y * WHEEL_LINES,
            MouseWheelUnit::Page => delta.y * to_f32(session.size.lines),
            MouseWheelUnit::Point => {
                self.scroll_points += delta.y;
                let lines = (self.scroll_points / layout.cell.y).trunc();
                self.scroll_points = lines.mul_add(-layout.cell.y, self.scroll_points);
                lines
            }
        };
        // A wheel step is a handful of lines; the cast cannot truncate.
        #[allow(clippy::cast_possible_truncation)]
        let lines = lines.round() as i32;
        if lines == 0 {
            return;
        }

        let mode = *session.term.lock().mode();
        if Self::reporting(session, modifiers) {
            let cell = pos.map_or((0, 0), |p| {
                let (l, c, _) = layout.cell_at(p, session.size);
                (l, c)
            });
            let code = if lines > 0 { 64 } else { 65 };
            for _ in 0..lines.unsigned_abs() {
                report(session, code, modifiers, cell, true);
            }
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let key: &[u8] = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
            let bytes: Vec<u8> = key.repeat(lines.unsigned_abs() as usize);
            session.write(bytes);
        } else {
            session.term.lock().scroll_display(Scroll::Delta(lines));
        }
    }
}

/// Send a mouse report in the encoding the program asked for.
fn report(session: &Session, code: u8, m: Modifiers, (line, col): (usize, usize), pressed: bool) {
    let held = 4 * u8::from(m.shift) + 8 * u8::from(m.alt) + 16 * u8::from(m.ctrl);
    let mode = *session.term.lock().mode();
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if pressed { 'M' } else { 'm' };
        let msg = format!("\x1b[<{};{};{}{end}", code + held, col + 1, line + 1);
        session.write(msg.into_bytes());
        return;
    }
    // The legacy encoding has no release per button, only "3", and cannot
    // say a position past 223 (or 2015 in its UTF-8 variant).
    let code = if pressed { code } else { 3 };
    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let mut msg = vec![0x1b, b'[', b'M', 32 + code + held];
    for v in [col, line] {
        let v = v + 33;
        if v < 128 || !utf8 {
            let Ok(b) = u8::try_from(v) else { return };
            msg.push(b);
        } else if v < 2048 {
            let Some(c) = char::from_u32(u32::try_from(v).unwrap_or(0)) else { return };
            let mut buf = [0; 4];
            msg.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        } else {
            return;
        }
    }
    session.write(msg);
}

/// The selection's text, if any.
pub fn selected_text(session: &Session) -> Option<String> {
    session.term.lock().selection_to_string()
}

/// Back to the live screen and drop the selection, as typing should.
pub fn on_input(session: &Session) {
    let mut term = session.term.lock();
    term.scroll_display(Scroll::Bottom);
    term.selection = None;
}

/// Scroll the history by a screen.
pub fn scroll_page(session: &Session, up: bool) {
    let mut term = session.term.lock();
    term.scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
}

/// The pixel rect of the cursor, for placing an input method's window.
pub fn cursor_rect(layout: &Layout, snap: &Snapshot) -> Rect {
    let (line, col) = snap.cursor.map_or((0, 0), |(l, c, _)| (l, c));
    layout.cell_rect(line.min(layout.lines().saturating_sub(1)), col, 1)
}
