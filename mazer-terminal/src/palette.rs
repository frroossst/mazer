//! Turning a cell's colour into pixels.
//!
//! The 16 base colours are GNOME Terminal's Tango palette, the 256-colour
//! cube and grey ramp are xterm's, and any colour a program changed with an
//! OSC sequence (`Term::colors`) wins over both.

use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use eframe::egui::Color32;

const TANGO: [Rgb; 16] = [
    rgb(0x2e, 0x34, 0x36),
    rgb(0xcc, 0x00, 0x00),
    rgb(0x4e, 0x9a, 0x06),
    rgb(0xc4, 0xa0, 0x00),
    rgb(0x34, 0x65, 0xa4),
    rgb(0x75, 0x50, 0x7b),
    rgb(0x06, 0x98, 0x9a),
    rgb(0xd3, 0xd7, 0xcf),
    rgb(0x55, 0x57, 0x53),
    rgb(0xef, 0x29, 0x29),
    rgb(0x8a, 0xe2, 0x34),
    rgb(0xfc, 0xe9, 0x4f),
    rgb(0x72, 0x9f, 0xcf),
    rgb(0xad, 0x7f, 0xa8),
    rgb(0x34, 0xe2, 0xe2),
    rgb(0xee, 0xee, 0xec),
];

pub const FOREGROUND: Rgb = rgb(0xd3, 0xd7, 0xcf);
pub const BACKGROUND: Rgb = rgb(0x1e, 0x22, 0x24);
const CURSOR: Rgb = rgb(0xd3, 0xd7, 0xcf);

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

pub const fn to_color32(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

/// The default colour at `index` of alacritty's 269-slot colour table
/// (0..256 indexed, then the named colours from `Foreground` on).
pub fn default_color(index: usize) -> Rgb {
    match index {
        0..16 => TANGO[index],
        16..232 => {
            let i = index - 16;
            let level = |v: usize| -> u8 {
                if v == 0 { 0 } else { u8::try_from(55 + v * 40).unwrap_or(u8::MAX) }
            };
            rgb(level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        232..256 => {
            let v = u8::try_from(8 + (index - 232) * 10).unwrap_or(u8::MAX);
            rgb(v, v, v)
        }
        _ => named_default(index),
    }
}

fn named_default(index: usize) -> Rgb {
    const FG: usize = NamedColor::Foreground as usize;
    const BG: usize = NamedColor::Background as usize;
    const CUR: usize = NamedColor::Cursor as usize;
    const DIM_BLACK: usize = NamedColor::DimBlack as usize;
    const DIM_WHITE: usize = NamedColor::DimWhite as usize;
    const BRIGHT_FG: usize = NamedColor::BrightForeground as usize;
    const DIM_FG: usize = NamedColor::DimForeground as usize;
    match index {
        FG | BRIGHT_FG => FOREGROUND,
        BG => BACKGROUND,
        CUR => CURSOR,
        DIM_BLACK..=DIM_WHITE => dim(TANGO[index - DIM_BLACK]),
        DIM_FG => dim(FOREGROUND),
        _ => FOREGROUND,
    }
}

fn dim(c: Rgb) -> Rgb {
    c * 0.66
}

/// The colour at `index`, a program's override first.
pub fn lookup(colors: &Colors, index: usize) -> Rgb {
    colors[index].unwrap_or_else(|| default_color(index))
}

/// A cell's foreground. Bold text in one of the 8 normal colours is drawn in
/// its bright twin, as GNOME Terminal does with "bold is bright".
pub fn foreground(colors: &Colors, color: Color, flags: Flags) -> Rgb {
    let rgb = match color {
        Color::Spec(rgb) => rgb,
        Color::Indexed(i) => {
            let i = usize::from(i);
            let i = if flags.contains(Flags::BOLD) && i < 8 { i + 8 } else { i };
            lookup(colors, i)
        }
        Color::Named(name) => {
            let mut i = name as usize;
            if flags.contains(Flags::BOLD) && i < 8 {
                i += 8;
            }
            lookup(colors, i)
        }
    };
    if flags.contains(Flags::DIM) { dim(rgb) } else { rgb }
}

pub fn background(colors: &Colors, color: Color) -> Rgb {
    match color {
        Color::Spec(rgb) => rgb,
        Color::Indexed(i) => lookup(colors, usize::from(i)),
        Color::Named(name) => lookup(colors, name as usize),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_corners_match_xterm() {
        assert_eq!(default_color(16), rgb(0, 0, 0));
        assert_eq!(default_color(231), rgb(255, 255, 255));
        assert_eq!(default_color(196), rgb(255, 0, 0));
        assert_eq!(default_color(232), rgb(8, 8, 8));
        assert_eq!(default_color(255), rgb(238, 238, 238));
    }

    #[test]
    fn bold_normal_colour_is_bright() {
        let colors = Colors::default();
        let red = foreground(&colors, Color::Named(NamedColor::Red), Flags::BOLD);
        assert_eq!(red, TANGO[9]);
        let fg = foreground(&colors, Color::Named(NamedColor::Foreground), Flags::BOLD);
        assert_eq!(fg, FOREGROUND);
    }
}
