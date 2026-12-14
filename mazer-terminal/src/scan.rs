//! Finding mazer equations in the text on screen.
//!
//! An equation is written as in a mazer note: `(show EXPR)`. On a line of
//! its own it is a displayed equation; inside a sentence it is inline. The
//! grid's rows are joined where the program's text wrapped, so a form split
//! across rows is still found, and every character keeps its cell.

/// A cell of the viewport: (line, column).
pub type Cell = (usize, usize);

/// One visible row: its characters with their columns, and whether the text
/// continues on the next row (the terminal wrapped it).
pub struct Row {
    pub chars: Vec<(usize, char)>,
    pub wraps: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    /// The text between `(show` and the closing parenthesis, trimmed.
    pub inner: String,
    /// The cells of the whole form, `(show` to `)`, in reading order.
    pub cells: Vec<Cell>,
    /// Alone on its line (leading indentation and a reply bullet allowed).
    pub display: bool,
}

/// Characters a line may start with before a displayed equation: spaces and
/// the bullets Claude Code puts before a reply.
const fn is_lead(c: char) -> bool {
    c.is_whitespace() || matches!(c, '⏺' | '●' | '•' | '>' | '│')
}

/// Every complete `(show …)` form on screen.
pub fn find(rows: &[Row]) -> Vec<Found> {
    let mut out = Vec::new();
    let mut line_start = 0;
    while line_start < rows.len() {
        // One logical line: rows joined while they wrap.
        let mut text: Vec<char> = Vec::new();
        let mut cells: Vec<Cell> = Vec::new();
        let mut row = line_start;
        loop {
            for &(col, c) in &rows[row].chars {
                text.push(c);
                cells.push((row, col));
            }
            if !rows[row].wraps || row + 1 >= rows.len() {
                break;
            }
            row += 1;
        }
        find_in_line(&text, &cells, &mut out);
        line_start = row + 1;
    }
    out
}

fn find_in_line(text: &[char], cells: &[Cell], out: &mut Vec<Found>) {
    const OPEN: [char; 5] = ['(', 's', 'h', 'o', 'w'];
    let mut i = 0;
    while i + OPEN.len() < text.len() {
        let is_open = text[i..i + OPEN.len()] == OPEN && text[i + OPEN.len()].is_whitespace();
        // `\(show` is prose in a note, and stays prose here.
        let escaped = i > 0 && text[i - 1] == '\\';
        if !is_open || escaped {
            i += 1;
            continue;
        }
        let Some(end) = closing(text, i) else {
            i += 1;
            continue;
        };
        let inner: String = text[i + OPEN.len()..end].iter().collect();
        let display = text[..i].iter().all(|&c| is_lead(c))
            && text[end + 1..].iter().all(|c| c.is_whitespace());
        out.push(Found { inner: inner.trim().to_owned(), cells: cells[i..=end].to_vec(), display });
        i = end + 1;
    }
}

/// The index of the `)` that closes the `(` at `open`, skipping string
/// literals and `;` comments as the mazer reader does.
const fn closing(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut i = open;
    while i < text.len() {
        let c = text[i];
        if in_string {
            match c {
                '\\' => i += 1,
                '"' => in_string = false,
                _ => {}
            }
        } else {
            match c {
                '"' => in_string = true,
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(lines: &[(&str, bool)]) -> Vec<Row> {
        lines
            .iter()
            .map(|(text, wraps)| Row { chars: text.chars().enumerate().collect(), wraps: *wraps })
            .collect()
    }

    #[test]
    fn inline_and_display() {
        let found = find(&rows(&[
            ("so the area is (show (frac 1 2)) here", false),
            ("", false),
            ("  (show (= y (^ x 2)))  ", false),
            ("⏺ (show x)", false),
        ]));
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].inner, "(frac 1 2)");
        assert!(!found[0].display);
        assert_eq!(found[0].cells.first(), Some(&(0, 15)));
        assert_eq!(found[0].cells.last(), Some(&(0, 31)));
        assert!(found[1].display);
        assert_eq!(found[1].inner, "(= y (^ x 2))");
        assert!(found[2].display);
    }

    #[test]
    fn a_wrapped_form_is_joined() {
        let found = find(&rows(&[("text (show (+ a", true), (" b)) more", false)]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].inner, "(+ a b)");
        assert_eq!(found[0].cells.last(), Some(&(1, 3)));
    }

    #[test]
    fn prose_strings_and_unclosed_forms() {
        let found = find(&rows(&[
            ("(show me the money", false),
            ("\\(show x) is prose", false),
            ("(showx) is not a form", false),
            ("(show (text \"a ) b\"))", false),
        ]));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].inner, "(text \"a ) b\")");
    }
}
