//! Typst emitters for the keywords of `keywords/notation.rs`.

use std::fmt::Write as _;
use std::slice;

use mazer_syntax::{Diag, DiagCode, Node, NodeKind, Sym};

use super::{Typst, TypstFn, signs};
use crate::call::Call;
use crate::display::display_name;
use crate::mathml::Prec;

/// Most primes `(prime x n)` writes as marks; a larger count is written as `x^((n))`.
const MAX_PRIMES: usize = 8;

/// The width of a table rule and of the frame of `box`.
const RULE: &str = "0.5pt";

/// The emitters of this file, by the keyword's primary name.
pub(super) fn emitters() -> Vec<(&'static str, TypstFn)> {
    fn e(name: &'static str, f: TypstFn) -> (&'static str, TypstFn) {
        (name, f)
    }
    vec![
        e("subscript", |call, out| out.sub(call.req(0), call.req(1))),
        e("quote", |call, out| {
            let body = call.req(0);
            match body.as_ident() {
                Some(name) => out.name(name),
                None => out.expr(body),
            }
        }),
        e("text", text),
        e("superscript", |call, out| out.sup(call.req(0), call.req(1))),
        e("bar", |call, out| accent(call, out, "macron", "overline")),
        e("hat", |call, out| accent(call, out, "hat", "hat")),
        e("dot", |call, out| accent(call, out, "dot", "dot")),
        e("ddot", |call, out| accent(call, out, "dot.double", "dot.double")),
        e("arrow", |call, out| accent(call, out, "arrow", "arrow")),
        e("box", boxed),
        e("prime", prime),
        e("funcapp", |call, out| out.application(call.req(0), call.rest())),
        e("mat", |call, out| grid(call, out, None)),
        e("vec", |call, out| {
            let items = call.rest();
            out.call("vec", |o| o.separated(",", items));
        }),
        e("det", |call, out| grid(call, out, Some("|"))),
        e("table", table),
        e("ty-judge", ty_judge),
        e("bb", |call, out| font(call.req(0), out, Font::DoubleStruck)),
        e("cal", |call, out| font(call.req(0), out, Font::Script)),
        e("frak", |call, out| font(call.req(0), out, Font::Fraktur)),
        e("bold", |call, out| font(call.req(0), out, Font::Bold)),
        e("rm", |call, out| font(call.req(0), out, Font::Roman)),
        e("cases", cases),
    ]
}

/// `(text w ...)`: the words of every argument, single-spaced, in one string.
fn text(call: &Call<'_>, out: &mut Typst<'_>) {
    let mut words: Vec<String> = Vec::new();
    for arg in call.rest() {
        let piece = match &arg.kind {
            NodeKind::Ident(name) => name.as_str().to_owned(),
            NodeKind::Str(text) => text.to_string(),
            // A number as written, or a list as its source text.
            _ => arg.to_string(),
        };
        words.extend(piece.split_whitespace().map(str::to_owned));
    }
    out.text_run(&words.join(" "));
}

/// An accent over the argument. A name or number takes the narrow accent
/// (`macron(x)`), anything else the wide one where Typst has one
/// (`overline(a + b)`); Typst stretches the others (`hat`, `arrow`) itself.
fn accent(call: &Call<'_>, out: &mut Typst<'_>, narrow: &str, wide: &str) {
    let x = call.req(0);
    let single = match &x.kind {
        NodeKind::Ident(name) => name.as_str().chars().count() == 1 || display_name(*name).is_some(),
        NodeKind::Number(text) => text.chars().count() == 1,
        _ => false,
    };
    out.call(if single { narrow } else { wide }, |o| o.expr(x));
}

/// `(box x)`: a frame around the argument, in display style like LaTeX's
/// `\boxed`. Typst math has no frame of its own, so this is a code-mode `box`
/// holding an equation; its text edges are the glyph bounds, so the frame
/// fits tall content.
fn boxed(call: &Call<'_>, out: &mut Typst<'_>) {
    let x = call.req(0);
    let inner = out.inline_math(|o| o.call("display", |o| o.expr(x)));
    out.code(&format!(
        "box(stroke: {RULE}, inset: 0.25em, text(top-edge: \"bounds\", bottom-edge: \"bounds\", {inner}))"
    ));
}

/// `(prime x [n])`: `x'`, `x''`, ... as a postfix, or `x^((n))` for a count that
/// is not a small plain number.
fn prime(call: &Call<'_>, out: &mut Typst<'_>) {
    let x = call.req(0);
    let Some(count) = call.opt(1) else {
        out.braced_operand(x, Prec::Postfix, b'\'');
        out.raw("'");
        return;
    };
    match plain_count(count) {
        // No primes at all: just the operand, exactly as if `prime` were not there.
        Some(0) => out.expr(x),
        Some(n) => {
            out.braced_operand(x, Prec::Postfix, b'\'');
            out.raw(&"'".repeat(n));
        }
        None => {
            out.braced_operand(x, Prec::Postfix, b'^');
            out.out.push('^');
            // The outer parentheses group the script; the inner ones show.
            out.group(|o| o.fence("(", ")", |o| o.expr(count)));
        }
    }
}

/// The count of a `prime` as a small plain number, if it is one.
fn plain_count(count: &Node) -> Option<usize> {
    match &count.kind {
        NodeKind::Number(text) => text.parse::<usize>().ok().filter(|&n| n <= MAX_PRIMES),
        _ => None,
    }
}

/// The cells of a matrix or table row: the items of a list, or the node
/// itself as a single cell.
fn cells_of(node: &Node) -> &[Node] {
    node.as_list().unwrap_or_else(|| slice::from_ref(node))
}

/// `mat` and `det`: `mat(a, b; c, d)`, one row per argument, with `delim` if
/// it is not the default parentheses. A row with no cells holds `""`, since
/// Typst would otherwise drop it.
fn grid(call: &Call<'_>, out: &mut Typst<'_>, delim: Option<&str>) {
    out.call("mat", |o| {
        if let Some(delim) = delim {
            o.out.push_str("delim: \"");
            o.text(delim);
            o.out.push('"');
            if !call.rest().is_empty() {
                o.out.push_str(", ");
            }
        }
        for (i, row) in call.rest().iter().enumerate() {
            if i > 0 {
                o.out.push_str("; ");
            }
            match cells_of(row) {
                [] => o.raw("\"\""),
                cells => o.separated(",", cells),
            }
        }
    });
}

/// How a table looks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TableStyle {
    Grid,
    Clean,
    Plain,
}

/// `(table ...)`: see the keyword doc. Rows and directives are interpreted
/// here, never rendered as function applications. Typst math has no table
/// with rules, so this is a code-mode `table` in a `box` centred on the math
/// axis, each cell an inline equation (cells are in text style, as in a LaTeX
/// `array`). The rules match the LaTeX output: every one for `grid`, a frame
/// and a rule under the first row of a table with a header for `clean`, none
/// for `plain`.
fn table(call: &Call<'_>, out: &mut Typst<'_>) {
    let mut style = TableStyle::Grid;
    let mut aligns: Vec<&'static str> = Vec::new();
    let mut rows: Vec<(bool, &[Node])> = Vec::new();

    for arg in call.rest() {
        let Some(items) = arg.as_list().filter(|items| !items.is_empty()) else {
            // A non-list (or an empty list) is a single-cell row.
            rows.push((false, slice::from_ref(arg)));
            continue;
        };
        match items[0].as_ident().map(Sym::as_str) {
            Some("align") => {
                let given: Vec<&'static str> = items[1..].iter().map(align_value).collect();
                if !given.is_empty() {
                    aligns = given;
                }
            }
            Some("style") => match items.get(1).and_then(Node::as_ident).map(Sym::as_str) {
                Some("grid") => style = TableStyle::Grid,
                Some("clean") => style = TableStyle::Clean,
                Some("plain") => style = TableStyle::Plain,
                _ => out.report(
                    Diag::warning(DiagCode::Other, arg.span, "`style` expects `grid`, `clean` or `plain`")
                        .with_help("(style grid|clean|plain)"),
                ),
            },
            Some("header") => rows.push((true, &items[1..])),
            Some("row") => rows.push((false, &items[1..])),
            // A bare list is a row of its own.
            _ => rows.push((false, items)),
        }
    }

    let columns = rows.iter().map(|&(_, cells)| cells.len()).max().unwrap_or(0).max(1);
    let has_header = rows.iter().any(|&(header, _)| header);
    let column = |i: usize| aligns.get(i).or_else(|| aligns.last()).copied().unwrap_or("left");

    let mut args = format!("columns: {columns}, align: (");
    for i in 0..columns {
        if i > 0 {
            args.push_str(", ");
        }
        args.push_str(column(i));
    }
    // A one-element array needs its trailing comma.
    args.push_str(if columns == 1 { ",)" } else { ")" });
    match style {
        TableStyle::Grid => {
            let _ = write!(args, ", stroke: {RULE}");
        }
        TableStyle::Clean => {
            args.push_str(", stroke: none");
            let mut below: Vec<usize> = vec![0];
            if has_header && !rows.is_empty() {
                below.push(1);
            }
            below.push(rows.len());
            below.dedup();
            for y in below {
                let _ = write!(args, ", table.hline(y: {y}, stroke: {RULE})");
            }
            for x in [0, columns] {
                let _ = write!(args, ", table.vline(x: {x}, stroke: {RULE})");
            }
        }
        TableStyle::Plain => args.push_str(", stroke: none"),
    }
    for &(header, cells) in &rows {
        for j in 0..columns {
            args.push_str(", ");
            // A short row is padded: the table would otherwise pull the next
            // row's cells up into it.
            let Some(node) = cells.get(j) else {
                args.push_str("[]");
                continue;
            };
            let math = out.inline_math(|o| {
                if header {
                    font(node, o, Font::Bold);
                } else {
                    o.expr(node);
                }
            });
            args.push_str(&math);
        }
    }
    out.code(&format!("box(baseline: 50% - 0.25em, table({args}))"));
}

/// A column-alignment word as a Typst alignment; unknown words are left.
fn align_value(node: &Node) -> &'static str {
    let word = match &node.kind {
        NodeKind::Ident(name) => name.as_str(),
        NodeKind::Str(text) => text,
        _ => "",
    };
    match word {
        "right" | "r" => "right",
        "center" | "centre" | "c" | "middle" | "m" => "center",
        _ => "left",
    }
}

/// `(ty-judge name (premises...) conclusion)`: premises over a bar, the
/// conclusion under it and the rule name to the right. All of it is one
/// `display(...)` call, so a script after the rule attaches to all of it and
/// the fraction is in display style, like LaTeX's `\dfrac`.
fn ty_judge(call: &Call<'_>, out: &mut Typst<'_>) {
    let (name, premises, conclusion) = (call.req(0), call.req(1), call.req(2));
    out.call("display", |o| {
        o.call("frac", |o| {
            let premises = cells_of(premises);
            if premises.is_empty() {
                o.raw("\"\"");
            }
            for (i, premise) in premises.iter().enumerate() {
                if i > 0 {
                    o.raw(" wide ");
                }
                o.expr(premise);
            }
            o.out.push_str(", ");
            o.expr(conclusion);
        });
        o.raw(" thick ");
        // A rule name such as T-VAR is upright text, not an italic variable.
        match &name.kind {
            NodeKind::Ident(word) => o.text_run(word.as_str()),
            NodeKind::Str(text) => o.text_run(text),
            _ => o.expr(name),
        }
    });
}

/// `(cases (value condition) ...)`: `cases(& value && quad condition, ...)`.
/// The alignment points make both columns left-aligned, as in LaTeX's
/// `cases`, with a quad between them.
fn cases(call: &Call<'_>, out: &mut Typst<'_>) {
    out.call("cases", |o| {
        for (i, clause) in call.rest().iter().enumerate() {
            let items = cells_of(clause);
            if let [_, _, extra, ..] = items {
                o.report(
                    Diag::warning(DiagCode::Other, extra.span, "a `cases` clause is a value and an optional condition")
                        .with_help("(cases (value condition) ...)"),
                );
            }
            if i > 0 {
                o.out.push_str(", ");
            }
            o.out.push_str("& ");
            match items.first() {
                Some(value) => o.expr(value),
                None => o.raw("\"\""),
            }
            if let Some(condition) = items.get(1) {
                o.out.push_str(" && quad ");
                o.expr(condition);
            }
        }
    });
}

/// A font variant for `bb`, `cal`, `frak`, `bold` and `rm`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Font {
    Bold,
    DoubleStruck,
    Script,
    Fraktur,
    Roman,
}

/// A font variant: `bb(...)`, `cal(...)`, `frak(...)`, `upright(bold(...))`
/// (upright, like `MathML`'s `bold` and LaTeX's `\mathbf`; Typst's `bold`
/// alone keeps letters italic) or `upright(...)`. Typst sets any argument in
/// any of these, so unlike LaTeX there is nothing to warn about. A plain name
/// inside is the name, even if it is a keyword (`(rm integral)` is the word),
/// as in the other targets.
fn font(x: &Node, out: &mut Typst<'_>, font: Font) {
    let body = |o: &mut Typst<'_>| match &x.kind {
        NodeKind::Ident(name) if display_name(*name).is_none() => o.name(*name),
        NodeKind::Number(text) if !text.starts_with('-') => o.raw(&signs::number(text)),
        _ => o.expr(x),
    };
    match font {
        Font::Bold => out.call("upright", |o| o.call("bold", body)),
        Font::DoubleStruck => out.call("bb", body),
        Font::Script => out.call("cal", body),
        Font::Fraktur => out.call("frak", body),
        Font::Roman => out.call("upright", body),
    }
}
