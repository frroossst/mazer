//! Spellings: the Typst for each keyword sign and for delimiters, the escaping
//! rules for names, numbers and strings, and the scanning that keeps tokens
//! apart.

use std::collections::HashSet;
use std::sync::LazyLock;

use crate::display::display_names;

/// The Typst spelling of a keyword sign (the `MathML` glyph, e.g. `∫`). Every
/// sign in the registry has an entry; a test checks it. Glyphs are written as
/// themselves, words as Typst's math operators.
pub(super) fn sign(sign: &str) -> Option<&'static str> {
    Some(match sign {
        "+" => "+",
        "\u{2212}" => "-",
        // Typst shows `*` as the asterisk operator ∗, as LaTeX does.
        "*" => "*",
        "\u{f7}" => "\u{f7}",
        "\u{d7}" => "\u{d7}",
        "=" => "=",
        "\u{2260}" => "\u{2260}",
        "<" => "<",
        ">" => ">",
        "\u{2264}" => "\u{2264}",
        "\u{2265}" => "\u{2265}",
        "\u{2248}" => "\u{2248}",
        "\u{2208}" => "\u{2208}",
        "\u{2209}" => "\u{2209}",
        "\u{2282}" => "\u{2282}",
        "\u{2286}" => "\u{2286}",
        "\u{2287}" => "\u{2287}",
        "\u{222a}" => "\u{222a}",
        "\u{2229}" => "\u{2229}",
        "\u{2227}" => "\u{2227}",
        "\u{2228}" => "\u{2228}",
        "\u{ac}" => "\u{ac}",
        "\u{27f9}" => "\u{27f9}",
        "\u{27fa}" => "\u{27fa}",
        "\u{2200}" => "\u{2200}",
        "\u{2203}" => "\u{2203}",
        "\u{2192}" => "\u{2192}",
        "\u{222b}" => "\u{222b}",
        "\u{2211}" => "\u{2211}",
        "\u{220f}" => "\u{220f}",
        "\u{2202}" => "\u{2202}",
        // Escaped: a bare `!` is a factorial of whatever precedes it.
        "!" => "\\!",
        // On an empty string: a bare `′` is a prime on whatever precedes it,
        // even across a space.
        "\u{2032}" => "\"\"'",
        "lim" => "lim",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "cot" => "cot",
        "sec" => "sec",
        "cosec" => "op(\"cosec\")",
        "arcsin" => "arcsin",
        "arccos" => "arccos",
        "arctan" => "arctan",
        "ln" => "ln",
        "log" => "log",
        "exp" => "exp",
        _ => return None,
    })
}

/// The characters Typst's lexer reads as opening or closing delimiters
/// (Unicode math class Opening or Closing, plus Typst's own overrides). One of
/// them inside the arguments of a math function must be matched, so a lone
/// one in a name is escaped.
const DELIMITERS: &str = "()[]{}\u{2308}\u{2309}\u{230a}\u{230b}\u{231c}\u{231d}\u{231e}\u{231f}\
    \u{2772}\u{2773}\u{27e6}\u{27e7}\u{27e8}\u{27e9}\u{27ea}\u{27eb}\u{27ec}\u{27ed}\u{27ee}\u{27ef}\
    \u{2983}\u{2984}\u{2985}\u{2986}\u{2987}\u{2988}\u{2989}\u{298a}\u{298b}\u{298c}\u{298d}\u{298e}\
    \u{298f}\u{2990}\u{2991}\u{2992}\u{2993}\u{2994}\u{2995}\u{2996}\u{2997}\u{2998}\u{29d8}\u{29d9}\
    \u{29da}\u{29db}\u{29fc}\u{29fd}\u{23b0}\u{23b1}\u{27c5}\u{27c6}";

/// The Typst for an `lr(...)` delimiter. `""` is none. Every delimiter
/// character is escaped, so an unmatched one cannot unbalance the arguments of
/// `lr`; `lr` scales an escaped delimiter all the same.
pub(super) fn delimiter(delim: &str) -> String {
    let mut out = String::with_capacity(delim.len() + 2);
    for ch in delim.chars() {
        if DELIMITERS.contains(ch) || (ch.is_ascii_punctuation() && ch != '|') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// The glyphs of the display table (`α`, `→`, `⊢`), which Typst takes as they are.
static GLYPHS: LazyLock<HashSet<char>> = LazyLock::new(|| {
    display_names()
        .iter()
        .filter_map(|d| {
            let mut chars = d.unicode.chars();
            chars.next().filter(|_| chars.next().is_none())
        })
        .collect()
});

/// A name (or display glyph) as Typst math, character by character: letters
/// and digits as they are, display-table glyphs as they are unless Typst
/// would read them as a delimiter, and every other character escaped with
/// `\` (ASCII punctuation is Typst syntax; an unknown symbol might be a
/// delimiter). Control characters and whitespace are dropped.
pub(super) fn spell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_control() || ch.is_whitespace() {
            continue;
        }
        let plain = ch.is_alphanumeric() || (GLYPHS.contains(&ch) && !DELIMITERS.contains(ch) && !ch.is_ascii());
        if !plain {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// A number as written, with a space between an exponent's `e` and its digits:
/// Typst reads `e2` as one (unknown) variable.
pub(super) fn number(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 1);
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        out.push(ch);
        if matches!(ch, 'e' | 'E') && chars.peek().is_some_and(char::is_ascii_digit) {
            out.push(' ');
        }
    }
    out
}

/// Escapes `text` for inside a Typst string literal: `\` and `"` are escaped,
/// line breaks and tabs become spaces, other control characters are dropped.
pub(super) fn escape_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Whether `prev` followed directly by `next` would run together into one
/// token: two letters or digits (`x2`, `xthin` are single identifiers), or
/// the first two characters of a shorthand (`->`, `<=`, `!=`, `|]`, `..`).
pub(super) fn would_fuse(prev: char, next: char) -> bool {
    (prev.is_alphanumeric() && next.is_alphanumeric()) || ("-:!.<>=|~[".contains(prev) && ">-=:.<~|]".contains(next))
}

/// Whether `s` ends in a script group: `_(...)` (`mark` is `_`) or `^(...)`
/// (`mark` is `^`). Strings and escaped characters are skipped while matching
/// the parentheses.
pub(super) fn ends_in_script(s: &str, mark: u8) -> bool {
    let Some(open) = last_group_start(s) else {
        return false;
    };
    let bytes = s.as_bytes();
    open > 0 && bytes[open - 1] == mark && !escaped(bytes, open - 1)
}

/// If `s` ends in a `)` that closes a group, the byte index of its `(`.
fn last_group_start(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.last() != Some(&b')') {
        return None;
    }
    let mut stack: Vec<usize> = Vec::new();
    let mut last = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            // An escape takes the next character. A multi-byte one is skipped
            // only in part, which is harmless: its other bytes are never ASCII.
            b'\\' => i += 1,
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' => stack.push(i),
            b')' => last = stack.pop(),
            _ => {}
        }
        i += 1;
    }
    // `last` is the group closed by the final `)`, unless that `)` was inside
    // a string or escaped (then the loop never saw it as the last byte).
    last.filter(|_| !escaped(bytes, bytes.len() - 1))
}

/// Whether the byte at `at` is escaped by an odd run of backslashes before it.
fn escaped(bytes: &[u8], at: usize) -> bool {
    bytes[..at].iter().rev().take_while(|&&b| b == b'\\').count() % 2 == 1
}
