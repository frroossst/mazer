//! Typst emitters for the keywords of `keywords/algebra.rs`.

use super::{Typst, TypstFn};
use crate::call::Call;
use crate::mathml::{Assoc, Prec};

/// The emitters of this file, by the keyword's primary name.
pub(super) fn emitters() -> Vec<(&'static str, TypstFn)> {
    fn e(name: &'static str, f: TypstFn) -> (&'static str, TypstFn) {
        (name, f)
    }
    vec![
        e("+", add),
        e("-", subtract),
        e("*", |call, out| nary("\u{d7}", Prec::Multiplicative, Assoc::Both, call, out)),
        e("/", divide),
        e("^", |call, out| out.sup(call.req(0), call.req(1))),
        e("sqrt", |call, out| {
            let radicand = call.req(0);
            out.call("sqrt", |o| o.expr(radicand));
        }),
        e("root", |call, out| {
            let (index, radicand) = (call.req(0), call.req(1));
            out.call("root", |o| {
                o.expr(index);
                o.out.push_str(", ");
                o.expr(radicand);
            });
        }),
        e("jux", |call, out| out.juxtapose(call.rest())),
        e("=", |call, out| nary("=", Prec::Relation, Assoc::Neither, call, out)),
        e("!=", |call, out| relation("\u{2260}", call, out)),
        e("<", |call, out| nary("<", Prec::Relation, Assoc::Neither, call, out)),
        e(">", |call, out| nary(">", Prec::Relation, Assoc::Neither, call, out)),
        e("<=", |call, out| nary("\u{2264}", Prec::Relation, Assoc::Neither, call, out)),
        e(">=", |call, out| nary("\u{2265}", Prec::Relation, Assoc::Neither, call, out)),
        e("approx", |call, out| relation("\u{2248}", call, out)),
        e("set", |call, out| {
            let elements = call.rest();
            out.fence("{", "}", |o| o.separated(",", elements));
        }),
        e("in", |call, out| relation("\u{2208}", call, out)),
        e("notin", |call, out| relation("\u{2209}", call, out)),
        e("subset", |call, out| relation("\u{2286}", call, out)),
        e("superset", |call, out| relation("\u{2287}", call, out)),
        e("union", |call, out| nary("\u{222a}", Prec::Additive, Assoc::Both, call, out)),
        e("intersect", |call, out| nary("\u{2229}", Prec::Multiplicative, Assoc::Both, call, out)),
        e("and", |call, out| nary("\u{2227}", Prec::And, Assoc::Both, call, out)),
        e("or", |call, out| nary("\u{2228}", Prec::Or, Assoc::Both, call, out)),
        e("not", |call, out| out.prefix("\u{ac}", call.req(0), Prec::Not)),
        e("implies", |call, out| {
            out.binary("\u{27f9}", Prec::Implication, Assoc::Neither, call.req(0), call.req(1));
        }),
        e("iff", |call, out| {
            out.binary("\u{27fa}", Prec::Implication, Assoc::Neither, call.req(0), call.req(1));
        }),
        e("forall", |call, out| out.binder("\u{2200}", call.req(0), call.req(1))),
        e("exists", |call, out| out.binder("\u{2203}", call.req(0), call.req(1))),
        e("paren", |call, out| {
            let body = call.req(0);
            out.fence("(", ")", |o| o.expr(body));
        }),
        e("bracket", |call, out| {
            let body = call.req(0);
            out.fence("[", "]", |o| o.expr(body));
        }),
        e("brace", |call, out| {
            let body = call.req(0);
            out.fence("{", "}", |o| o.expr(body));
        }),
        e("frac", |call, out| out.frac(call.req(0), call.req(1))),
    ]
}

/// A two-argument relation.
fn relation(op: &str, call: &Call<'_>, out: &mut Typst<'_>) {
    out.binary(op, Prec::Relation, Assoc::Neither, call.req(0), call.req(1));
}

/// An n-ary infix row of `op`. Never called with no operands: every keyword that
/// uses it has a sign, so the dispatcher renders `(and)` as the bare sign.
fn nary(op: &str, prec: Prec, assoc: Assoc, call: &Call<'_>, out: &mut Typst<'_>) {
    out.infix(op, prec, assoc, call.rest());
}

fn add(call: &Call<'_>, out: &mut Typst<'_>) {
    match call.rest() {
        [term] => out.prefix("+", term, Prec::BigOp),
        terms => out.infix("+", Prec::Additive, Assoc::Both, terms),
    }
}

fn subtract(call: &Call<'_>, out: &mut Typst<'_>) {
    match call.rest() {
        [term] => out.prefix("-", term, Prec::BigOp),
        terms => out.infix("-", Prec::Additive, Assoc::Left, terms),
    }
}

fn divide(call: &Call<'_>, out: &mut Typst<'_>) {
    match call.rest() {
        [den] => out.call("frac", |o| {
            o.out.push_str("1, ");
            o.expr(den);
        }),
        [num, den] => out.frac(num, den),
        terms => out.infix("\u{f7}", Prec::Multiplicative, Assoc::Left, terms),
    }
}
