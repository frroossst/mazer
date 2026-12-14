//! Typesetting Typst maths into pixels, on a worker thread.
//!
//! The UI asks for an equation with `Typesetter::get`; the first ask queues
//! it and returns `Pending`, and when the worker is done the window is
//! repainted and the same ask returns the texture. Results are kept for the
//! session, keyed by everything that changes the picture.
//!
//! Typst runs with its own bundled fonts (New Computer Modern Math) and no
//! file system, packages or clock: an equation can only be maths.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime};
use typst::syntax::{FileId, Source};
use typst::text::{Font, FontBook};
use typst::utils::{LazyHash, Scalar};
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;

/// What one picture depends on.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Request {
    /// Typst math markup, without the surrounding `$`.
    pub math: String,
    /// Display style (`$ x $`, own line) or inline (`$x$`).
    pub display: bool,
    /// Font size in hundredths of a point, so the key can be hashed.
    pub size_centi_pt: u32,
    /// Physical pixels per point, in hundredths.
    pub scale_centi: u32,
    pub color: [u8; 3],
    /// The maths font's family name; it must be bundled or in `MATH_FONTS`.
    pub font: &'static str,
}

/// System maths fonts offered besides Typst's bundled New Computer Modern
/// Math, as (family, file). Missing files are skipped.
const MATH_FONTS: [(&str, &str); 3] = [
    ("Noto Sans Math", "/usr/share/fonts/truetype/noto/NotoSansMath-Regular.ttf"),
    ("TeX Gyre Pagella Math", "/usr/share/texmf/fonts/opentype/public/tex-gyre-math/texgyrepagella-math.otf"),
    ("TeX Gyre Schola Math", "/usr/share/texmf/fonts/opentype/public/tex-gyre-math/texgyreschola-math.otf"),
];

/// Inline equations get one terminal row, where a stacked fraction would be
/// unreadably small, so inline fractions are written flat, `a/b`, with
/// parentheses around a numerator or denominator that is more than one
/// term, as in running text.
const INLINE_RULES: &str = r#"#let flat-atom(x) = {
  let f = repr(x.func())
  if f in ("text", "symbol", "attach", "root", "lr", "op", "styled") { return true }
  if f == "sequence" {
    let ops = ("+", "−", "-", "=", "<", ">", "±", "∓", "·", "×", ",", "/")
    return x.children.all(c => not (c.has("text") and c.text in ops))
  }
  false
}
#show math.frac: f => {
  let wrap(x) = if flat-atom(x) { x } else { $(#x)$ }
  $#wrap(f.num) \/ #wrap(f.denom)$
}
"#;

pub enum Picture {
    Pending,
    Ready { texture: TextureHandle, size: Vec2 },
    Failed(String),
}

enum Slot {
    Pending,
    Ready { texture: TextureHandle, size: Vec2 },
    Failed(String),
}

/// A picture not drawn for this long is dropped, freeing its texture; if it
/// comes back into view it is typeset again.
const KEEP_UNUSED: Duration = Duration::from_secs(120);
/// How often the unused pictures are looked for.
const SWEEP_EVERY: Duration = Duration::from_secs(15);

pub struct Typesetter {
    /// Each picture, with when it was last asked for.
    slots: HashMap<Request, (Slot, Instant)>,
    last_sweep: Instant,
    to_worker: Sender<Request>,
    from_worker: Receiver<(Request, Result<ColorImage, String>)>,
}

impl Typesetter {
    pub fn new(ctx: &egui::Context) -> Self {
        let (to_worker, requests) = mpsc::channel::<Request>();
        let (results, from_worker) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("typst".into())
            .spawn(move || {
                // Built when the first equation is asked for, so a terminal
                // that never shows one never loads Typst's fonts and library.
                let mut shared: Option<Shared> = None;
                for request in requests {
                    let shared = shared.get_or_insert_with(|| {
                        let started = Instant::now();
                        let built = Shared::new();
                        crate::debug::log(format_args!("typst setup {:?}", started.elapsed()));
                        built
                    });
                    let started = Instant::now();
                    let result = shared.render(&request);
                    // Typst memoizes across compiles; without an age limit
                    // its cache only grows. Ten compiles is what its own
                    // watch mode keeps.
                    typst::comemo::evict(10);
                    crate::debug::log(format_args!("typeset {:?} {}", started.elapsed(), request.math));
                    if results.send((request, result)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })
            .expect("spawning the typesetting thread");
        Self { slots: HashMap::new(), last_sweep: Instant::now(), to_worker, from_worker }
    }

    /// Take in what the worker has finished.
    pub fn collect(&mut self, ctx: &egui::Context) {
        while let Ok((request, result)) = self.from_worker.try_recv() {
            let slot = match result {
                Ok(image) => {
                    let scale = f32::from(u16::try_from(request.scale_centi).unwrap_or(100)) / 100.0;
                    #[allow(clippy::cast_precision_loss)] // pictures are far below 2^24 pixels
                    let size = Vec2::new(image.size[0] as f32, image.size[1] as f32) / scale;
                    let name = format!("eq-{}", request.math);
                    let texture = ctx.load_texture(name, image, TextureOptions::LINEAR);
                    Slot::Ready { texture, size }
                }
                Err(e) => Slot::Failed(e),
            };
            self.slots.insert(request, (slot, Instant::now()));
        }
        if self.last_sweep.elapsed() >= SWEEP_EVERY {
            self.last_sweep = Instant::now();
            self.slots.retain(|_, (slot, used)| {
                matches!(slot, Slot::Pending) || used.elapsed() < KEEP_UNUSED
            });
        }
    }

    pub fn get(&mut self, request: &Request) -> Picture {
        let Some((slot, used)) = self.slots.get_mut(request) else {
            // The worker only stops when this side is dropped.
            let _ = self.to_worker.send(request.clone());
            self.slots.insert(request.clone(), (Slot::Pending, Instant::now()));
            return Picture::Pending;
        };
        *used = Instant::now();
        match slot {
            Slot::Pending => Picture::Pending,
            Slot::Ready { texture, size } => Picture::Ready { texture: texture.clone(), size: *size },
            Slot::Failed(e) => Picture::Failed(e.clone()),
        }
    }
}

/// The parts of a Typst world that every equation shares.
struct Shared {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
}

impl Shared {
    fn new() -> Self {
        let mut fonts: Vec<Font> =
            typst_assets::fonts().flat_map(|data| Font::iter(Bytes::new(data))).collect();
        for (_, file) in MATH_FONTS {
            if let Some(data) = crate::fonts::map(file) {
                fonts.extend(Font::iter(Bytes::new(data)));
            }
        }
        Self {
            library: LazyHash::new(Library::builder().build()),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
        }
    }

    fn render(&self, r: &Request) -> Result<ColorImage, String> {
        let pixmap = self.pixmap(r)?;
        let size = [pixmap.width() as usize, pixmap.height() as usize];
        Ok(ColorImage::from_rgba_premultiplied(size, pixmap.data()))
    }

    fn pixmap(&self, r: &Request) -> Result<tiny_skia::Pixmap, String> {
        let [red, green, blue] = r.color;
        let size = f64::from(r.size_centi_pt) / 100.0;
        let body = if r.display {
            format!("$ {} $", r.math)
        } else {
            format!("{INLINE_RULES}${}$", r.math)
        };
        let text = format!(
            "#set page(width: auto, height: auto, margin: 1pt, fill: none)\n\
             #set text(size: {size}pt, fill: rgb({red}, {green}, {blue}), top-edge: \"bounds\", bottom-edge: \"bounds\")\n\
             #show math.equation: set text(font: \"{font}\")\n\
             {body}\n",
            font = r.font,
        );
        self.pixmap_of(text, f64::from(r.scale_centi) / 100.0)
    }

    fn pixmap_of(&self, text: String, scale: f64) -> Result<tiny_skia::Pixmap, String> {
        let world = OneShot { shared: self, source: Source::detached(text) };
        let document = typst::compile::<PagedDocument>(&world).output.map_err(|errors| {
            errors.iter().map(|e| e.message.to_string()).collect::<Vec<_>>().join("; ")
        })?;
        let page = document.pages().first().ok_or("Typst produced no page")?;
        let options = typst_render::RenderOptions {
            pixel_per_pt: Scalar::new(scale),
            render_bleed: false,
        };
        Ok(typst_render::render(page, &options))
    }
}

/// A world holding one equation's source.
struct OneShot<'a> {
    shared: &'a Shared,
    source: Source,
}

impl World for OneShot<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.shared.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.shared.book
    }
    fn main(&self) -> FileId {
        self.source.id()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.source.id() { Ok(self.source.clone()) } else { Err(FileError::AccessDenied) }
    }
    fn file(&self, _id: FileId) -> FileResult<Bytes> {
        Err(FileError::AccessDenied)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.shared.fonts.get(index).cloned()
    }
    fn today(&self, _offset: Option<typst::foundations::Duration>) -> Option<Datetime> {
        None
    }
}

/// Typeset outside the UI, for tests and debugging.
#[cfg(test)]
pub fn render_once(request: &Request) -> Result<ColorImage, String> {
    Shared::new().render(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(math: &str, display: bool) -> Request {
        Request {
            math: math.to_owned(),
            display,
            size_centi_pt: 1300,
            scale_centi: 100,
            color: [0xd3, 0xd7, 0xcf],
            font: "TeX Gyre Pagella Math",
        }
    }

    #[test]
    fn a_fraction_is_taller_than_a_line() {
        let inline = render_once(&request("x", false)).unwrap();
        let frac = render_once(&request("integral_0^oo r^n e^(-k r) dif r = (n!)/(k^(n+1))", true))
            .unwrap();
        assert!(frac.size[1] > inline.size[1]);
        assert!(frac.size[0] > 100);
    }

    #[test]
    fn bad_markup_is_an_error_not_a_panic() {
        assert!(render_once(&request("frac(1,", false)).is_err());
    }

    /// Writes a sample sheet of maths fonts and sizes to the directory named
    /// by `MAZER_FONT_SAMPLES`, for choosing a default by eye.
    #[test]
    #[ignore = "writes PNG files; run by hand"]
    fn font_samples() {
        let dir = std::env::var("MAZER_FONT_SAMPLES").expect("MAZER_FONT_SAMPLES");
        let shared = Shared::new();
        let fonts = [
            ("New Computer Modern Math", 400),
            ("New Computer Modern Math", 450),
            ("Noto Sans Math", 400),
            ("TeX Gyre Pagella Math", 400),
            ("TeX Gyre Schola Math", 400),
        ];
        let math = "integral_0^oo r^n e^(-k r) dif r = (n!)/(k^(n+1)) quad sum_(n=0)^oo x^n/(n!) = e^x quad alpha beta gamma";
        for (i, (font, weight)) in fonts.iter().enumerate() {
            for size in [15, 18] {
                let text = format!(
                    "#set page(width: auto, height: auto, margin: 4pt, fill: rgb(30, 34, 36))\n\
                     #set text(size: {size}pt, fill: rgb(211, 215, 207))\n\
                     #show math.equation: set text(font: \"{font}\", weight: {weight})\n\
                     $ {math} $\n"
                );
                let png = shared.pixmap_of(text, 1.0).unwrap().encode_png().unwrap();
                std::fs::write(format!("{dir}/font-{i}-{size}.png"), png).unwrap();
            }
        }
    }
}

