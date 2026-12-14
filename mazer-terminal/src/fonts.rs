//! The terminal's fonts, found through fontconfig (`fc-match`): a monospace
//! family in four styles, then fallbacks for maths symbols, CJK and
//! everything else. A style the family lacks borrows its regular face (Geist
//! Mono has no italic); a family that is not installed falls back to
//! `DejaVu Sans Mono`, then to egui's built-in monospace font.

use std::process::Command;
use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

pub const REGULAR: &str = "term";
pub const BOLD: &str = "term-bold";
pub const ITALIC: &str = "term-italic";
pub const BOLD_ITALIC: &str = "term-bold-italic";

pub const DEFAULT_FAMILY: &str = "GeistMono Nerd Font Mono";
const FALLBACK_FAMILY: &str = "DejaVu Sans Mono";

/// (egui family, fontconfig styles to try in order)
/// The regular face is found by `find_regular` and is listed only for its slot.
const STYLES: [(&str, &[&str]); 4] = [
    (REGULAR, &[]),
    (BOLD, &["Bold"]),
    (ITALIC, &["Italic", "Oblique"]),
    (BOLD_ITALIC, &["Bold Italic", "Bold Oblique"]),
];

/// Families tried in order after the main face, for glyphs it lacks.
const FALLBACKS: [&str; 4] =
    ["Noto Sans Math", "DejaVu Sans", "Noto Sans CJK SC", "Symbols Nerd Font Mono"];

/// The file of `family` in `style`, if that family (not fontconfig's nearest
/// substitute) is installed with that exact style.
#[allow(clippy::literal_string_with_formatting_args)] // `%{family}` is fc-match's format, not Rust's
fn find(family: &str, style: &str) -> Option<String> {
    let out = Command::new("fc-match")
        .args(["-f", "%{family}\n%{style}\n%{file}", &format!("{family}:style={style}")])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut lines = text.lines();
    let (families, styles, file) = (lines.next()?, lines.next()?, lines.next()?);
    let same_family = families.split(',').any(|f| f.eq_ignore_ascii_case(family));
    let same_style = styles.split(',').any(|s| s.eq_ignore_ascii_case(style));
    (same_family && same_style).then(|| file.to_owned())
}

/// The upright, normal-weight face, which some families call "Book".
fn find_regular(family: &str) -> Option<String> {
    find(family, "Regular").or_else(|| find(family, "Book"))
}

/// A font file mapped into memory rather than read: only the pages of the
/// glyphs actually drawn become resident, and they are the kernel's to drop
/// and share. The mapping lives as long as the process, as the fonts do.
///
/// (Read into a `Vec`, egui would also keep a second copy of every file,
/// which for a Nerd Font and a CJK collection is tens of megabytes.)
pub fn map(file: &str) -> Option<memmap2::Mmap> {
    let handle = std::fs::File::open(file).ok()?;
    // SAFETY: font files are not written while we run; a font package being
    // upgraded underneath at the same moment could show wrong glyphs, as in
    // every program that maps its fonts.
    unsafe { memmap2::Mmap::map(&handle) }.ok()
}

fn load(defs: &mut FontDefinitions, file: String) -> Option<String> {
    if !defs.font_data.contains_key(&file) {
        let bytes: &'static [u8] = Box::leak(Box::new(map(&file)?));
        defs.font_data.insert(file.clone(), Arc::new(FontData::from_static(bytes)));
    }
    Some(file)
}

/// The four faces of `family`, or `None` when it has no regular face.
fn faces(defs: &mut FontDefinitions, family: &str) -> Option<[String; 4]> {
    let regular = load(defs, find_regular(family)?)?;
    let mut out: [String; 4] = std::array::from_fn(|_| regular.clone());
    for (slot, (_, styles)) in out.iter_mut().zip(STYLES).skip(1) {
        let file = styles.iter().find_map(|s| find(family, s));
        if let Some(name) = file.and_then(|f| load(defs, f)) {
            *slot = name;
        }
    }
    Some(out)
}

pub fn install(ctx: &egui::Context, family: &str) {
    let mut defs = FontDefinitions::default();
    let builtin_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();

    let main = faces(&mut defs, family).or_else(|| {
        eprintln!("mazer-terminal: font `{family}` not found, using {FALLBACK_FAMILY}");
        faces(&mut defs, FALLBACK_FAMILY)
    });
    let fallbacks: Vec<String> = FALLBACKS
        .iter()
        .filter_map(|f| find_regular(f).and_then(|file| load(&mut defs, file)))
        .collect();

    for (i, (name, _)) in STYLES.iter().enumerate() {
        let mut chain: Vec<String> = main.as_ref().map(|m| m[i].clone()).into_iter().collect();
        chain.extend(fallbacks.iter().cloned());
        // egui's monospace list: its Hack face, then its emoji fonts.
        chain.extend(builtin_mono.iter().cloned());
        defs.families.insert(FontFamily::Name((*name).into()), chain);
    }
    ctx.set_fonts(defs);
}
