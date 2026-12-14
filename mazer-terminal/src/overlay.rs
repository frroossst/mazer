//! Drawing typeset equations over their `(show …)` source.
//!
//! Each frame runs in three steps: `plan` finds the equations on screen and
//! the size of each picture, the caller lays the rows out (a row holding an
//! equation is made as tall as the picture, pushing the rows below it down,
//! see `view::Layout`), and `draw` paints the pictures over their source.
//!
//! - A displayed equation (the form alone on its line) is drawn from the
//!   form's first column, as wide as the rest of the window allows.
//! - An inline equation is drawn in the columns of its source on its row,
//!   with fractions written flat. One that wraps across rows is left as
//!   source. Hovering an inline equation shows it larger, with its source.
//!
//! A picture wider than its space is typeset again at a smaller size rather
//! than scaled on screen, which would blur it.
//!
//! The source stays in the grid underneath: selecting or copying gets the
//! source, and selecting over an equation, or the cursor entering it (as
//! when typing one at a prompt), shows the source again. Ctrl+Shift+M turns
//! the drawing off and on.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, Vec2};

use crate::palette;
use crate::scan::{self, Found};
use crate::typeset::{Picture, Request, Typesetter};
use crate::view::{Layout, Metrics, Run, Snapshot, to_f32};

/// Equations are set this much larger than the terminal text (13 -> 18pt),
/// in TeX Gyre Pagella Math: both chosen by eye from a sample sheet, as
/// Computer Modern at text size was too thin and small on screen.
const MATH_SCALE: f32 = 1.4;
const MATH_FONT: &str = "TeX Gyre Pagella Math";
/// How much larger than the text the hover view of an equation is.
const HOVER_SCALE: f32 = 2.0;
/// Space kept above and below a picture inside its row.
const ROW_PADDING: f32 = 3.0;
/// Space kept left and right of an inline picture.
const SIDE_PADDING: f32 = 2.0;

pub struct Equations {
    typesetter: Typesetter,
    /// mazer source -> Typst markup, or why it is not an equation.
    converted: HashMap<String, Result<String, String>>,
    pub enabled: bool,
}

/// One equation ready to draw.
pub struct Plan {
    found: Found,
    texture: TextureHandle,
    size: Vec2,
    first: (usize, usize),
    last: (usize, usize),
    bg: Color32,
}

/// The runs of cells `Layout::new` draws at another width: each inline
/// equation's source, as wide as its picture.
pub fn runs(plans: &[Plan]) -> Vec<Run> {
    plans
        .iter()
        .filter(|p| !p.found.display)
        .map(|p| Run {
            line: p.first.0,
            first: p.first.1,
            last: p.last.1,
            width: 2.0f32.mul_add(SIDE_PADDING, p.size.x),
        })
        .collect()
}

/// Row heights for `Layout::new`: each row holding an equation made tall
/// enough for it (a picture over several rows grows the first of them).
pub fn row_heights(plans: &[Plan], lines: usize, cell: f32) -> Vec<f32> {
    let mut heights = vec![cell; lines];
    for plan in plans {
        let needed = 2.0f32.mul_add(ROW_PADDING, plan.size.y);
        let others = to_f32(plan.last.0 - plan.first.0) * cell;
        if let Some(h) = heights.get_mut(plan.first.0) {
            *h = h.max(needed - others);
        }
    }
    heights
}

impl Equations {
    pub fn new(ctx: &egui::Context) -> Self {
        Self { typesetter: Typesetter::new(ctx), converted: HashMap::new(), enabled: true }
    }

    fn request(&mut self, ui: &egui::Ui, inner: &str, display: bool, size: f32) -> Option<Request> {
        let math = self
            .converted
            .entry(inner.to_owned())
            .or_insert_with(|| crate::bridge::to_typst(inner))
            .as_ref()
            .ok()?
            .clone();
        let fg = palette::FOREGROUND;
        // Sizes are a few points and scales a few units; neither truncates.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let centi = |v: f32| (v * 100.0).round() as u32;
        Some(Request {
            math,
            display,
            size_centi_pt: centi(size),
            scale_centi: centi(ui.ctx().pixels_per_point()),
            color: [fg.r, fg.g, fg.b],
            font: MATH_FONT,
        })
    }

    /// The equations on screen whose pictures are ready, with their sizes.
    pub fn plan(&mut self, ui: &egui::Ui, metrics: Metrics, snap: &Snapshot) -> Vec<Plan> {
        self.typesetter.collect(ui.ctx());
        if !self.enabled {
            return Vec::new();
        }
        scan::find(&snap.rows())
            .into_iter()
            .filter_map(|found| self.plan_one(ui, metrics, snap, found))
            .collect()
    }

    fn plan_one(&mut self, ui: &egui::Ui, metrics: Metrics, snap: &Snapshot, found: Found) -> Option<Plan> {
        let (&first, &last) = (found.cells.first()?, found.cells.last()?);
        let cursor_inside = snap.cursor.is_some_and(|(l, c, _)| found.cells.contains(&(l, c)));
        let selected = found.cells.iter().any(|&(l, c)| snap.at(l, c).is_some_and(|d| d.selected));
        if cursor_inside || selected || (!found.display && first.0 != last.0) {
            return None;
        }
        let request = self.request(ui, &found.inner, found.display, metrics.font_size * MATH_SCALE)?;
        let Picture::Ready { texture, size } = self.typesetter.get(&request) else { return None };

        // A displayed equation may use the rest of the window; an inline one
        // its source's cells plus the blank cells at the end of its row,
        // since the text after it moves along to make room.
        let end_col = if found.display {
            snap.columns
        } else {
            let trailing = (0..snap.columns)
                .rev()
                .take_while(|&c| snap.at(last.0, c).is_none_or(|d| d.c == ' '))
                .count();
            last.1 + 1 + trailing.saturating_sub(1)
        };
        let width = metrics.cell.x.mul_add(to_f32(end_col.saturating_sub(first.1)), -2.0 * SIDE_PADDING);
        let fit = (width / size.x).min(1.0);
        let (texture, size) = if fit < 1.0 {
            let mut small = request.clone();
            // Quarter points, rounded down, so it still fits and sizes repeat.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
            let centi = ((request.size_centi_pt as f32 * fit / 25.0).floor() * 25.0) as u32;
            small.size_centi_pt = centi.max(400);
            match self.typesetter.get(&small) {
                Picture::Ready { texture, size } if size.x <= width + 0.5 => (texture, size),
                // Until the smaller one is ready, the larger one scaled.
                _ => (texture, size * fit),
            }
        } else {
            (texture, size)
        };
        let bg = snap.at(first.0, first.1).map_or(snap.default_bg, |d| d.bg);
        Some(Plan { found, texture, size, first, last, bg })
    }

    pub fn draw(&mut self, ui: &egui::Ui, rect: Rect, layout: &Layout, columns: usize, metrics: Metrics, plans: &[Plan]) {
        let painter = ui.painter().with_clip_rect(rect);
        let ppp = ui.ctx().pixels_per_point();
        let snap_px = |v: f32| (v * ppp).round() / ppp;
        for plan in plans {
            let (first, last) = (plan.first, plan.last);
            let (top, bottom) = layout.rows(first.0, last.0);
            let right = if plan.found.display { layout.x(last.0, columns) } else { layout.x(last.0, last.1 + 1) };
            let hide = Rect::from_x_y_ranges(layout.x(first.0, first.1)..=right, top..=bottom);
            let y = snap_px(f32::midpoint(top, bottom) - plan.size.y / 2.0);
            let pad = if plan.found.display { 0.0 } else { SIDE_PADDING };
            let image = Rect::from_min_size(Pos2::new(snap_px(hide.min.x + pad), y), plan.size);
            painter.rect_filled(hide, 0.0, plan.bg);
            painter.image(plan.texture.id(), image, uv(), Color32::WHITE);
            if !plan.found.display {
                self.hover(ui, image, &plan.found, metrics);
            }
        }
    }

    /// Show the equation larger, with its source, while it is hovered.
    fn hover(&mut self, ui: &egui::Ui, image: Rect, found: &Found, metrics: Metrics) {
        let id = ui.id().with(("equation", found.cells.first()));
        let response = ui.interact(image, id, egui::Sense::hover());
        if !response.hovered() {
            return;
        }
        let Some(request) = self.request(ui, &found.inner, true, metrics.font_size * HOVER_SCALE) else {
            return;
        };
        let picture = self.typesetter.get(&request);
        response.on_hover_ui(|ui| {
            match picture {
                Picture::Ready { texture, size } => {
                    ui.image((texture.id(), size));
                }
                Picture::Failed(e) => {
                    ui.colored_label(Color32::LIGHT_RED, e);
                }
                Picture::Pending => {}
            }
            ui.label(egui::RichText::new(format!("(show {})", found.inner)).monospace().weak());
        });
    }
}

const fn uv() -> Rect {
    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
}
