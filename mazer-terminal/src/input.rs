//! Keyboard input as the bytes a program reads, xterm style.
//!
//! Printable text arrives as `egui::Event::Text` and is handled by the caller;
//! this module encodes the keys that have no text of their own (arrows,
//! function keys, Enter, ...) and Ctrl/Alt chords.

use alacritty_terminal::term::TermMode;
use eframe::egui::{Key, Modifiers};

/// xterm's modifier parameter: 1 + shift + 2·alt + 4·ctrl.
fn modifier_param(m: Modifiers) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl)
}

const fn has_modifiers(m: Modifiers) -> bool {
    m.shift || m.alt || m.ctrl
}

/// `CSI 1 ; m X` with modifiers, else `SS3 X` in application cursor mode or
/// `CSI X`. Used for arrows, Home and End.
fn cursor_key(letter: char, m: Modifiers, mode: TermMode) -> Vec<u8> {
    if has_modifiers(m) {
        format!("\x1b[1;{}{letter}", modifier_param(m)).into_bytes()
    } else if mode.contains(TermMode::APP_CURSOR) {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

/// `CSI n ~`, or `CSI n ; m ~` with modifiers.
fn tilde_key(n: u8, m: Modifiers) -> Vec<u8> {
    if has_modifiers(m) {
        format!("\x1b[{n};{}~", modifier_param(m)).into_bytes()
    } else {
        format!("\x1b[{n}~").into_bytes()
    }
}

/// F1–F4: `SS3 P..S`, or `CSI 1 ; m P..S` with modifiers.
fn pf_key(letter: char, m: Modifiers) -> Vec<u8> {
    if has_modifiers(m) {
        format!("\x1b[1;{}{letter}", modifier_param(m)).into_bytes()
    } else {
        format!("\x1bO{letter}").into_bytes()
    }
}

fn with_alt(m: Modifiers, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 1);
    if m.alt {
        out.push(0x1b);
    }
    out.extend_from_slice(bytes);
    out
}

/// The control byte of Ctrl+`key`, for the keys that have one.
const fn control_byte(key: Key) -> Option<u8> {
    let letter = match key {
        Key::A => b'a',
        Key::B => b'b',
        Key::C => b'c',
        Key::D => b'd',
        Key::E => b'e',
        Key::F => b'f',
        Key::G => b'g',
        Key::H => b'h',
        Key::I => b'i',
        Key::J => b'j',
        Key::K => b'k',
        Key::L => b'l',
        Key::M => b'm',
        Key::N => b'n',
        Key::O => b'o',
        Key::P => b'p',
        Key::Q => b'q',
        Key::R => b'r',
        Key::S => b's',
        Key::T => b't',
        Key::U => b'u',
        Key::V => b'v',
        Key::W => b'w',
        Key::X => b'x',
        Key::Y => b'y',
        Key::Z => b'z',
        Key::Space | Key::Num2 => return Some(0x00),
        Key::OpenBracket | Key::Num3 => return Some(0x1b),
        Key::Backslash | Key::Num4 => return Some(0x1c),
        Key::CloseBracket | Key::Num5 => return Some(0x1d),
        Key::Num6 => return Some(0x1e),
        Key::Slash | Key::Minus | Key::Num7 => return Some(0x1f),
        Key::Num8 => return Some(0x7f),
        _ => return None,
    };
    Some(letter - b'a' + 1)
}

/// The bytes for a key press, or `None` when the key is left to its
/// `Event::Text` (plain printable keys) or means nothing to a terminal.
pub fn encode_key(key: Key, m: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let bytes = match key {
        Key::ArrowUp => cursor_key('A', m, mode),
        Key::ArrowDown => cursor_key('B', m, mode),
        Key::ArrowRight => cursor_key('C', m, mode),
        Key::ArrowLeft => cursor_key('D', m, mode),
        Key::Home => cursor_key('H', m, mode),
        Key::End => cursor_key('F', m, mode),
        Key::Insert => tilde_key(2, m),
        Key::Delete => tilde_key(3, m),
        Key::PageUp => tilde_key(5, m),
        Key::PageDown => tilde_key(6, m),
        Key::F1 => pf_key('P', m),
        Key::F2 => pf_key('Q', m),
        Key::F3 => pf_key('R', m),
        Key::F4 => pf_key('S', m),
        Key::F5 => tilde_key(15, m),
        Key::F6 => tilde_key(17, m),
        Key::F7 => tilde_key(18, m),
        Key::F8 => tilde_key(19, m),
        Key::F9 => tilde_key(20, m),
        Key::F10 => tilde_key(21, m),
        Key::F11 => tilde_key(23, m),
        Key::F12 => tilde_key(24, m),
        // Shift+Enter is sent as Alt+Enter, which Claude Code and most line
        // editors take as "new line without submitting".
        Key::Enter if m.shift || m.alt => b"\x1b\r".to_vec(),
        Key::Enter => b"\r".to_vec(),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => with_alt(m, b"\t"),
        Key::Backspace if m.ctrl => with_alt(m, b"\x08"),
        Key::Backspace => with_alt(m, b"\x7f"),
        Key::Escape => b"\x1b".to_vec(),
        _ if m.ctrl && !m.shift => with_alt(m, &[control_byte(key)?]),
        _ => return None,
    };
    Some(bytes)
}

/// Text from the keyboard; with Alt held each character is sent ESC-prefixed.
pub fn encode_text(text: &str, m: Modifiers) -> Vec<u8> {
    with_alt(m, text.as_bytes())
}

/// Wrap pasted text in bracketed-paste markers when the program asked for
/// them, after stripping any markers inside the text so it cannot end the
/// paste early. Newlines become carriage returns, as a typed Enter would.
pub fn encode_paste(text: &str, mode: TermMode) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        let clean = text.replace("\x1b[200~", "").replace("\x1b[201~", "");
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        text.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;
    const CTRL: Modifiers = Modifiers::CTRL;
    const SHIFT: Modifiers = Modifiers::SHIFT;

    fn key(k: Key, m: Modifiers) -> Vec<u8> {
        encode_key(k, m, TermMode::empty()).unwrap()
    }

    #[test]
    fn arrows_follow_cursor_mode() {
        assert_eq!(key(Key::ArrowUp, NONE), b"\x1b[A");
        let app = encode_key(Key::ArrowUp, NONE, TermMode::APP_CURSOR).unwrap();
        assert_eq!(app, b"\x1bOA");
        assert_eq!(key(Key::ArrowLeft, CTRL), b"\x1b[1;5D");
        assert_eq!(key(Key::ArrowRight, SHIFT), b"\x1b[1;2C");
    }

    #[test]
    fn control_chords() {
        assert_eq!(key(Key::A, CTRL), [0x01]);
        assert_eq!(key(Key::D, CTRL), [0x04]);
        assert_eq!(key(Key::Space, CTRL), [0x00]);
        assert_eq!(key(Key::A, CTRL | Modifiers::ALT), [0x1b, 0x01]);
        assert_eq!(encode_key(Key::A, NONE, TermMode::empty()), None);
    }

    #[test]
    fn named_keys() {
        assert_eq!(key(Key::Enter, NONE), b"\r");
        assert_eq!(key(Key::Enter, SHIFT), b"\x1b\r");
        assert_eq!(key(Key::Tab, SHIFT), b"\x1b[Z");
        assert_eq!(key(Key::Backspace, NONE), b"\x7f");
        assert_eq!(key(Key::Delete, NONE), b"\x1b[3~");
        assert_eq!(key(Key::PageUp, CTRL), b"\x1b[5;5~");
        assert_eq!(key(Key::F1, NONE), b"\x1bOP");
        assert_eq!(key(Key::F5, NONE), b"\x1b[15~");
    }

    #[test]
    fn paste_is_bracketed_and_cannot_escape() {
        let out = encode_paste("a\nb\x1b[201~c", TermMode::BRACKETED_PASTE);
        assert_eq!(out, b"\x1b[200~a\rbc\x1b[201~");
        assert_eq!(encode_paste("a\r\nb", TermMode::empty()), b"a\rb");
    }
}
