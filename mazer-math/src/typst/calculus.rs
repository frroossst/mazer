//! Typst emitters for the keywords of `keywords/calculus.rs`.

use std::slice;

use mazer_syntax::Node;

use super::{Typst, TypstFn};
use crate::call::Call;
use crate::mathml::Prec;

/// The emitters of this file, by the keyword's primary name.
pub(super) fn emitters() -> Vec<(&'static str, TypstFn)> {
    fn e(name: &'static str, f: TypstFn) -> (&'static str, TypstFn) {
        (name, f)
    }
    vec![
        e("integral", integral),
        e("sum", |call, out| big_operator("\u{2211}", call, out)),
        e("prod", |call, out| big_operator("\u{220f}", call, out)),
        e("lim", lim),
        e("derivative", |call, out| operator_fraction(call, out, false)),
        e("partial", |call, out| operator_fraction(call, out, true)),
        e("dd", dd),
        e("evalat", evalat),
        e("sin", named_function),
        e("cos", named_function),
        e("tan", named_function),
        e("cot", named_function),
        e("sec", named_function),
        e("cosec", named_function),
        e("arcsin", named_function),
        e("arccos", named_function),
        e("arctan", named_function),
        e("ln", named_function),
        e("log", log),
        e("exp", |call, out| {
            let x = call.req(0);
            out.raw("e");
            out.superscript(x);
        }),
        e("abs", |call, out| {
            let x = call.req(0);
            out.call("abs", |o| o.expr(x));
        }),
        e("floor", |call, out| {
            let x = call.req(0);
            out.call("floor", |o| o.expr(x));
        }),
        e("ceil", |call, out| {
            let x = call.req(0);
            out.call("ceil", |o| o.expr(x));
        }),
        e("fact", |call, out| out.postfix("!", call.req(0))),
        e("binom", |call, out| {
            let (n, k) = (call.req(0), call.req(1));
            out.call("binom", |o| {
                o.expr(n);
                o.out.push_str(", ");
                o.expr(k);
            });
        }),
    ]
}

/// A named function with one argument. Typst has no `cosec`, and the inverses
/// `arcsin`, ... are written `sin^(-1)`, as in `MathML`. The function written
/// is the keyword's primary name, so aliases render the same.
fn named_function(call: &Call<'_>, out: &mut Typst<'_>) {
    let name = call.keyword.name;
    out.apply(
        |o| match name.strip_prefix("arc") {
            Some(base) => {
                o.raw(&operator(base));
                o.raw("^(-1)");
            }
            None => o.raw(&operator(name)),
        },
        slice::from_ref(call.req(0)),
    );
}

/// `sin`, `ln`, `op("cosec")`.
fn operator(name: &str) -> String {
    if name == "cosec" {
        "op(\"cosec\")".to_owned()
    } else {
        name.to_owned()
    }
}

/// `log`, with the base (written first) as a subscript.
fn log(call: &Call<'_>, out: &mut Typst<'_>) {
    let x = call.req(0);
    match call.opt(1) {
        Some(arg) => out.apply(
            |o| {
                o.raw("log");
                o.subscript(x);
            },
            slice::from_ref(arg),
        ),
        None => out.apply(|o| o.raw("log"), slice::from_ref(x)),
    }
}

/// `∑` or `∏` with its limits, then the body.
fn big_operator(sign: &str, call: &Call<'_>, out: &mut Typst<'_>) {
    let (body, var) = (call.req(0), call.req(1));
    out.raw(sign);
    match (call.opt(2), call.opt(3)) {
        (Some(lower), Some(upper)) => {
            out.out.push('_');
            out.group(|o| {
                o.expr(var);
                o.raw("=");
                o.expr(lower);
            });
            out.superscript(upper);
        }
        (Some(condition), None) => out.subscript(condition),
        (None, _) => out.subscript(var),
    }
    out.space();
    out.operand(body, Prec::BigOp);
}

/// `lim_(var → approach)`, then the body.
fn lim(call: &Call<'_>, out: &mut Typst<'_>) {
    let (var, approach) = (call.req(0), call.req(1));
    // An empty list `()` stands for "no side".
    let side = call.opt(3).filter(|s| !s.as_list().is_some_and(<[Node]>::is_empty));
    out.raw("lim_");
    out.group(|o| {
        o.expr(var);
        o.raw(" \u{2192} ");
        match side {
            Some(side) => o.sup(approach, side),
            None => o.expr(approach),
        }
    });
    if let Some(body) = call.opt(2) {
        out.space();
        out.operand(body, Prec::BigOp);
    }
}

/// One differential mark, `upright(d)` or `∂`, with the order as a superscript.
fn mark(out: &mut Typst<'_>, partial: bool, order: Option<&Node>) {
    out.raw(if partial { "\u{2202}" } else { "upright(d)" });
    if let Some(n) = order {
        out.superscript(n);
    }
}

/// The denominator `d var` or `d var^n`. No space between the two: Typst would
/// show one before a name written as a string.
fn denominator(out: &mut Typst<'_>, partial: bool, order: Option<&Node>, var: &Node) {
    mark(out, partial, None);
    match order {
        Some(n) => out.sup(var, n),
        None => out.operand(var, Prec::Atom),
    }
}

/// `d/dx body` (or `∂/∂x`): the operator as a fraction, then the body, with no
/// space between them (see [`denominator`]).
fn operator_fraction(call: &Call<'_>, out: &mut Typst<'_>, partial: bool) {
    let (body, var) = (call.req(0), call.req(1));
    let order = call.opt(2);
    out.call("frac", |o| {
        mark(o, partial, order);
        o.out.push_str(", ");
        denominator(o, partial, order, var);
    });
    // Same rule as the MathML emitter: no closing mark, so wrap a product.
    out.operand(body, Prec::Fraction);
}

/// `dy/dx`: the quantity is inside the numerator.
fn dd(call: &Call<'_>, out: &mut Typst<'_>) {
    let (y, var) = (call.req(0), call.req(1));
    let order = call.opt(2);
    out.call("frac", |o| {
        mark(o, false, order);
        o.operand(y, Prec::Fraction);
        o.out.push_str(", ");
        denominator(o, false, order, var);
    });
}

/// `lr(body|)_(...)` with the point (or `var=value`) as the subscript.
fn evalat(call: &Call<'_>, out: &mut Typst<'_>) {
    let body = call.req(0);
    out.fence("", "|", |o| o.operand(body, Prec::Fraction));
    match (call.opt(1), call.opt(2)) {
        (Some(var), Some(value)) => {
            out.out.push('_');
            out.group(|o| {
                o.expr(var);
                o.raw("=");
                o.expr(value);
            });
        }
        (Some(point), None) => out.subscript(point),
        _ => {}
    }
}

fn integral(call: &Call<'_>, out: &mut Typst<'_>) {
    let (body, var) = (call.req(0), call.req(1));
    out.raw("\u{222b}");
    match (call.opt(2), call.opt(3)) {
        (Some(lower), Some(upper)) => {
            out.subscript(lower);
            out.superscript(upper);
        }
        (Some(region), None) => out.subscript(region),
        _ => {}
    }
    out.space();
    out.operand(body, Prec::BigOp);
    // `dif` brings its own thin space.
    out.space();
    out.raw("dif");
    out.operand(var, Prec::Atom);
}
