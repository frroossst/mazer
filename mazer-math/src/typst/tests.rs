//! Tests of the Typst emitter.
//!
//! The parenthesis tests mirror the `parentheses` module of `mathml.rs` and
//! the LaTeX tests: the same inputs, with the Typst expected. Whether the
//! output compiles is checked out of band with `write_all_examples_typ`.

use std::cell::Cell;
use std::fmt::Write as _;

use mazer_syntax::{DiagCode, Diags, Node, Severity, Span};

use super::{Typst, emitter, signs};
use crate::display::display_names;
use crate::registry::registry;
use crate::testing::read;

thread_local! {
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
}

/// Whether [`super::emitter`] pretends no keyword has an emitter (on this thread).
pub(super) fn emitters_hidden() -> bool {
    HIDDEN.with(Cell::get)
}

/// Runs `f` as if no keyword had a Typst emitter (on this thread only).
fn without_emitters<R>(f: impl FnOnce() -> R) -> R {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            HIDDEN.with(|hidden| hidden.set(false));
        }
    }
    HIDDEN.with(|hidden| hidden.set(true));
    let _reset = Reset;
    f()
}

/// Renders `src`, returning the output and the diagnostics.
fn render(src: &str) -> (String, Diags) {
    let node = read(src);
    let mut diags = Diags::new();
    let out = crate::to_typst(&node, &mut diags);
    (out, diags)
}

/// Renders `src` and asserts it produced no diagnostics.
#[track_caller]
fn typst(src: &str) -> String {
    let (out, diags) = render(src);
    assert!(diags.is_empty(), "{src:?} gave diagnostics: {diags:?}");
    out
}

#[track_caller]
fn shows(cases: &[(&str, &str)]) {
    for &(src, expected) in cases {
        let out = typst(src);
        assert_eq!(out, expected, "{src}");
        assert_sane(src, &out);
    }
}

fn with(f: impl FnOnce(&mut Typst<'_>)) -> (String, Diags) {
    let mut diags = Diags::new();
    let mut out = Typst::new(&mut diags);
    f(&mut out);
    let out = out.finish();
    (out, diags)
}

// --- Registry-wide checks ------------------------------------------------------

/// Keywords allowed to have no Typst emitter. Empty: every keyword has one.
const WITHOUT_TYPST: &[&str] = &[];

#[test]
fn every_keyword_has_an_emitter() {
    let missing: Vec<&str> = registry()
        .iter()
        .filter(|k| emitter(k).is_none() && !WITHOUT_TYPST.contains(&k.name))
        .map(|k| k.name)
        .collect();
    assert!(missing.is_empty(), "keywords without a Typst emitter: {missing:?}");
    for name in WITHOUT_TYPST {
        assert!(
            registry().iter().any(|k| k.name == *name && emitter(k).is_none()),
            "`{name}` is allow-listed but has an emitter (or does not exist)"
        );
    }
}

/// Every emitter in the table belongs to a keyword, under its primary name
/// (an alias would never be looked up).
#[test]
fn every_emitter_has_a_keyword() {
    for name in super::EMITTERS.keys() {
        assert!(
            registry().iter().any(|k| k.name == *name),
            "Typst emitter `{name}` is not the primary name of a keyword"
        );
    }
}

#[test]
fn every_sign_has_a_spelling() {
    for keyword in registry() {
        if let Some(sign) = keyword.sign {
            assert!(
                signs::sign(sign).is_some(),
                "sign {sign:?} of `{}` has no Typst spelling",
                keyword.name
            );
        }
    }
}

#[test]
fn bare_signs() {
    shows(&[
        ("integral", "∫"),
        ("sum", "∑"),
        ("add", "+"),
        ("-", "-"),
        ("*", "*"),
        ("/", "÷"),
        ("neq", "≠"),
        ("leq", "≤"),
        ("geq", "≥"),
        ("subset", "⊂"),
        ("arrow", "→"),
        ("partial", "∂"),
        ("sin", "sin"),
        ("cosec", "op(\"cosec\")"),
        ("arcsin", "arcsin"),
        ("lim", "lim"),
        ("fact", "\\!"),
        ("prime", "\"\"'"),
        ("<", "<"),
        ("and", "∧"),
        ("implies", "⟹"),
    ]);
}

/// Every Typst identifier (two or more letters or digits in a row) the
/// emitters can write outside strings and code. An identifier fused from two
/// tokens (`xthin`, `e2`) is not in this list, so it is caught.
const KNOWN_WORDS: &[&str] = &[
    "frac", "sqrt", "root", "binom", "lr", "abs", "floor", "ceil", "mat", "vec", "cases", "delim", "upright",
    "bold", "bb", "cal", "frak", "display", "class", "op", "macron", "overline", "hat", "dot", "double", "arrow",
    "thin", "thick", "wide", "quad", "dif", "lim", "sin", "cos", "tan", "cot", "sec", "arcsin", "arccos",
    "arctan", "ln", "log", "exp",
];

/// The words of a code expression (`#box(...);`).
const CODE_WORDS: &[&str] = &[
    "box", "stroke", "inset", "pt", "em", "text", "top", "edge", "bottom", "baseline", "table", "columns",
    "align", "left", "right", "center", "none", "hline", "vline", "y", "x",
];

/// Checks what a Typst reader would see in `out`: brackets balanced outside
/// strings and escapes, every identifier known (nothing fused), no shorthand
/// formed by two tokens, nothing Typst reads as syntax left unescaped (`/`,
/// `@`, `$`, `\` at the end), and every code expression of the form
/// `#name(...);` whose equations (`$...$`) are sane too.
#[track_caller]
fn assert_sane(src: &str, out: &str) {
    let chars: Vec<char> = out.chars().collect();
    let mut stack: Vec<char> = Vec::new();
    let mut i = 0;
    let mut prev: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                assert!(i + 1 < chars.len() && !chars[i + 1].is_whitespace(), "{src}: dangling backslash in {out}");
                // The escape ends the token.
                prev = None;
                i += 2;
                continue;
            }
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += if chars[i] == '\\' { 2 } else { 1 };
                }
                assert!(i < chars.len(), "{src}: unclosed string in {out}");
            }
            '#' => {
                i = check_code(src, out, &chars, i + 1);
                prev = Some(';');
                continue;
            }
            '(' | '[' | '{' => stack.push(c),
            ')' | ']' | '}' => {
                let open = stack.pop();
                let expected = match c {
                    ')' => '(',
                    ']' => '[',
                    _ => '{',
                };
                assert_eq!(open, Some(expected), "{src}: unbalanced {c} in {out}");
            }
            '/' | '@' | '$' => panic!("{src}: unescaped {c} in {out}"),
            _ => {}
        }
        if let Some(p) = prev
            && p != ' '
            && "-:!.<>=|~[".contains(p)
            && ">-=:.<~|]".contains(c)
        {
            panic!("{src}: {p}{c} forms a shorthand in {out}");
        }
        if c.is_alphanumeric() {
            // Typst reads a number, then an identifier: letters and digits.
            let run: Vec<char> = chars[i..].iter().copied().take_while(|c| c.is_alphanumeric()).collect();
            let digits = run.iter().take_while(|c| c.is_numeric()).count();
            let word: String = run[digits..].iter().collect();
            if word.chars().count() > 1 {
                let field = prev == Some('.') && digits == 0;
                assert!(
                    KNOWN_WORDS.contains(&word.as_str()) && (!field || word == "double"),
                    "{src}: unknown or fused identifier `{word}` in {out}"
                );
            }
            prev = run.last().copied();
            i += run.len();
            continue;
        }
        prev = Some(c);
        i += 1;
    }
    assert!(stack.is_empty(), "{src}: unclosed {stack:?} in {out}");
}

/// Checks a code expression starting after its `#` at `start`; returns the
/// index after its closing `;`.
#[track_caller]
fn check_code(src: &str, out: &str, chars: &[char], start: usize) -> usize {
    let mut i = start;
    let mut depth = 0usize;
    // The code outside its strings and equations.
    let mut code = String::new();
    loop {
        assert!(i < chars.len(), "{src}: unterminated code in {out}");
        if !matches!(chars[i], '"' | '$') {
            code.push(chars[i]);
        }
        match chars[i] {
            '"' => {
                i += 1;
                while chars[i] != '"' {
                    i += if chars[i] == '\\' { 2 } else { 1 };
                }
            }
            '$' => {
                let end = i + 1 + chars[i + 1..].iter().position(|&c| c == '$').expect("closing $");
                let math: String = chars[i + 1..end].iter().collect();
                assert_eq!(math.trim(), math, "{src}: an inline equation with spaces would be a block, in {out}");
                assert_sane(src, &math);
                i = end;
            }
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    assert_eq!(chars.get(i + 1), Some(&';'), "{src}: code not ended by `;` in {out}");
                    for word in code.split(|c: char| !c.is_alphanumeric()) {
                        // A length: `0.5pt`.
                        let word = word.trim_start_matches(|c: char| c.is_ascii_digit());
                        assert!(
                            word.is_empty() || CODE_WORDS.contains(&word),
                            "{src}: unexpected `{word}` in code {code}"
                        );
                    }
                    return i + 2;
                }
            }
            _ => {}
        }
        i += 1;
    }
}

#[test]
fn every_example_renders_cleanly() {
    for keyword in registry() {
        for src in &keyword.examples {
            // Unlike LaTeX, Typst sets every font variant, so not even a warning.
            let out = typst(src);
            assert!(!out.trim().is_empty(), "`{}`: {src:?} rendered nothing", keyword.name);
            assert_sane(src, &out);
        }
    }
}

#[test]
fn every_display_name_emits_its_glyph() {
    for display in display_names() {
        let out = typst(display.name);
        assert!(out.ends_with(display.unicode), "`{}`: {out} does not show {}", display.name, display.unicode);
        assert_sane(display.name, &out);
        // Used as an operand and as a function argument too.
        for src in [format!("(+ {} a)", display.name), format!("(frac {} (f {} x))", display.name, display.name)] {
            let out = typst(&src);
            assert!(out.contains(display.unicode), "`{}`: {out}", display.name);
            assert_sane(&src, &out);
        }
    }
    shows(&[
        ("tau", "τ"),
        ("Gamma", "Γ"),
        ("to", "→"),
        ("infinity", "∞"),
        ("Reals", "ℝ"),
        ("turnstile", "⊢"),
        ("epsilon", "ε"),
        ("degree", "°"),
        ("(^ degree 2)", "°^(2)"),
        // A delimiter is escaped: alone, Typst would wait for its partner.
        ("langle", "\\⟨"),
        ("(frac langle 2)", "frac(\\⟨, 2)"),
        ("(jux langle a rangle)", "\\⟨ thin a thin \\⟩"),
    ]);
}

/// One exact output for every keyword and each of its optional forms.
const OUTPUTS: &[(&str, &str)] = &[
    ("(+ a b)", "a + b"),
    ("(+ 1 x (frac y 2))", "1 + x + frac(y, 2)"),
    ("(add a b c)", "a + b + c"),
    ("(+ x)", "+x"),
    ("(+)", "+"),
    ("(- t a)", "t - a"),
    ("(- x)", "-x"),
    ("(sub a b c)", "a - b - c"),
    ("(* a b)", "a × b"),
    ("(* 2 (+ a b) c)", "2 × (a + b) × c"),
    ("(mul x y)", "x × y"),
    ("(* x)", "x"),
    ("(/ 1 t)", "frac(1, t)"),
    ("(/ (+ a b) c)", "frac(a + b, c)"),
    ("(/ a b c)", "a ÷ b ÷ c"),
    ("(div x)", "frac(1, x)"),
    ("(^ x 2)", "x^(2)"),
    ("(^ (+ a b) n)", "(a + b)^(n)"),
    ("(pow e (- x))", "e^(-x)"),
    ("(sqrt x)", "sqrt(x)"),
    ("(sqrt (+ a b))", "sqrt(a + b)"),
    ("(root 3 x)", "root(3, x)"),
    ("(root n (+ a b))", "root(n, a + b)"),
    ("(jux a b c)", "a thin b thin c"),
    ("(jux x)", "x"),
    ("(juxtapose f (paren x))", "f thin (x)"),
    ("(= a b c)", "a = b = c"),
    ("(eq x (+ 1 y))", "x = 1 + y"),
    ("(!= a b)", "a ≠ b"),
    ("(neq x 0)", "x ≠ 0"),
    ("(< a b)", "a < b"),
    ("(lt 0 x 1)", "0 < x < 1"),
    ("(> a b)", "a > b"),
    ("(<= a b)", "a ≤ b"),
    ("(leq 0 x 1)", "0 ≤ x ≤ 1"),
    ("(>= a 0)", "a ≥ 0"),
    ("(geq x y z)", "x ≥ y ≥ z"),
    ("(approx x (/ 22 7))", "x ≈ frac(22, 7)"),
    ("(set a b c)", "{a, b, c}"),
    ("(set)", "{}"),
    ("(in a (set 1 2))", "a ∈ {1, 2}"),
    ("(notin 0 (set 1 2))", "0 ∉ {1, 2}"),
    ("(subset A B)", "A ⊆ B"),
    ("(superset A B)", "A ⊇ B"),
    ("(union A B C)", "A ∪ B ∪ C"),
    ("(intersect A (union B C))", "A ∩ (B ∪ C)"),
    ("(and p (or q r) s)", "p ∧ (q ∨ r) ∧ s"),
    ("(or p q r)", "p ∨ q ∨ r"),
    ("(not (and p q))", "¬(p ∧ q)"),
    ("(implies (and p q) r)", "p ∧ q ⟹ r"),
    ("(iff (= x 0) (= y 0))", "x = 0 ⟺ y = 0"),
    ("(forall x (> x 0))", "∀x. thin x > 0"),
    ("(forall alpha (jux alpha beta))", "∀α. thin α thin β"),
    ("(forall alpha ())", "∀α. thin \"\""),
    ("(exists x (= (* x x) 2))", "∃x. thin x × x = 2"),
    ("(paren (frac 1 2))", "(frac(1, 2))"),
    ("(bracket (frac a b))", "[frac(a, b)]"),
    ("(brace (+ a b))", "{a + b}"),
    ("(frac (+ a b) c)", "frac(a + b, c)"),
    ("(integral (sin x) x)", "∫ sin(x) dif x"),
    ("(integral (frac 1 x) x 1 b)", "∫_(1)^(b) frac(1, x) dif x"),
    ("(integral f V D)", "∫_(D) f dif V"),
    ("(sum (subscript a n) n)", "∑_(n) a_(n)"),
    ("(sum (frac 1 k) k 1 n)", "∑_(k=1)^(n) frac(1, k)"),
    ("(sum f x S)", "∑_(S) f"),
    ("(prod (frac 1 k) k 1 n)", "∏_(k=1)^(n) frac(1, k)"),
    ("(product f x S)", "∏_(S) f"),
    ("(lim x 0 (frac (sin x) x))", "lim_(x → 0) frac(sin(x), x)"),
    ("(limit n a (subscript a n) ())", "lim_(n → a) a_(n)"),
    ("(lim x 0 f +)", "lim_(x → 0^(+)) f"),
    ("(lim x 0)", "lim_(x → 0)"),
    ("(derivative (sin x) x)", "frac(upright(d), upright(d)x)sin(x)"),
    ("(deriv f t 2)", "frac(upright(d)^(2), upright(d)t^(2))f"),
    ("(derivative (jux f g) t)", "frac(upright(d), upright(d)t)(f thin g)"),
    ("(partial f x)", "frac(∂, ∂x)f"),
    ("(dd y x)", "frac(upright(d)y, upright(d)x)"),
    ("(dd x t 2)", "frac(upright(d)^(2)x, upright(d)t^(2))"),
    ("(evalat f x 0)", "lr(f|)_(x=0)"),
    ("(eval-at (frac 1 x) 2)", "lr(frac(1, x)|)_(2)"),
    ("(evalat f)", "lr(f|)"),
    ("(sin (+ x t))", "sin(x + t)"),
    ("(cos x)", "cos(x)"),
    ("(tan x)", "tan(x)"),
    ("(cot x)", "cot(x)"),
    ("(sec x)", "sec(x)"),
    ("(cosec x)", "op(\"cosec\")(x)"),
    ("(csc (+ x t))", "op(\"cosec\")(x + t)"),
    ("(arcsin x)", "sin^(-1)(x)"),
    ("(acos (frac x 2))", "cos^(-1)(frac(x, 2))"),
    ("(atan x)", "tan^(-1)(x)"),
    ("(ln (+ x 1))", "ln(x + 1)"),
    ("(log x)", "log(x)"),
    ("(log 2 x)", "log_(2)(x)"),
    ("(exp (frac x 2))", "e^(frac(x, 2))"),
    ("(abs (+ x 1))", "abs(x + 1)"),
    ("(floor (frac n 2))", "floor(frac(n, 2))"),
    ("(ceil x)", "ceil(x)"),
    ("(factorial (+ n 1))", "(n + 1)!"),
    ("(nCr (+ n 1) 2)", "binom(n + 1, 2)"),
    ("(subscript a (+ n 1))", "a_(n + 1)"),
    ("(quote x)", "x"),
    ("'integral", "\"integral\""),
    ("(text area under the curve)", "\"area under the curve\""),
    ("(text \"area under the curve\")", "\"area under the curve\""),
    ("(text for n 2)", "\"for n 2\""),
    ("(superscript (subscript a n) (+ n 1))", "a_(n)^(n + 1)"),
    ("(bar x)", "macron(x)"),
    ("(overline (+ a b))", "overline(a + b)"),
    ("(hat x)", "hat(x)"),
    ("(hat (subscript v i))", "hat(v_(i))"),
    ("(dot x)", "dot(x)"),
    ("(ddot (subscript q i))", "dot.double(q_(i))"),
    ("(arrow v)", "arrow(v)"),
    ("(arrow (+ a b))", "arrow(a + b)"),
    ("(box (frac 1 2))", "#box(stroke: 0.5pt, inset: 0.25em, text(top-edge: \"bounds\", bottom-edge: \"bounds\", $display(frac(1, 2))$));"),
    ("(prime f)", "f'"),
    ("(prime f 2)", "f''"),
    ("(prime f 0)", "f"),
    ("(prime f n)", "f^((n))"),
    ("(prime f 9)", "f^((9))"),
    ("(funcapp f x y)", "f(x, y)"),
    ("(fapp (+ f g) x)", "(f + g)(x)"),
    ("(funcapp f)", "f"),
    ("(mat (a b) (c d))", "mat(a, b; c, d)"),
    ("(matrix (1 0) (0 1))", "mat(1, 0; 0, 1)"),
    ("(mat (a) b)", "mat(a; b)"),
    ("(mat)", "mat()"),
    ("(vec x y z)", "vec(x, y, z)"),
    ("(det (a b) (c d))", "mat(delim: \"|\", a, b; c, d)"),
    ("(table (header Name Age) (row Alice 30) (row Bob 25))", "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, left), stroke: 0.5pt, $upright(bold(\"Name\"))$, $upright(bold(\"Age\"))$, $\"Alice\"$, $30$, $\"Bob\"$, $25$));"),
    ("(table (style clean) (align left right) (header n f) (row 1 (frac 1 2)))", "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, right), stroke: none, table.hline(y: 0, stroke: 0.5pt), table.hline(y: 1, stroke: 0.5pt), table.hline(y: 2, stroke: 0.5pt), table.vline(x: 0, stroke: 0.5pt), table.vline(x: 2, stroke: 0.5pt), $upright(bold(n))$, $upright(bold(f))$, $1$, $frac(1, 2)$));"),
    ("(table (style clean) (row a b) (row c d))", "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, left), stroke: none, table.hline(y: 0, stroke: 0.5pt), table.hline(y: 2, stroke: 0.5pt), table.vline(x: 0, stroke: 0.5pt), table.vline(x: 2, stroke: 0.5pt), $a$, $b$, $c$, $d$));"),
    ("(table (style plain) (a b) (c d))", "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, left), stroke: none, $a$, $b$, $c$, $d$));"),
    ("(table (align center right) (a b c))", "#box(baseline: 50% - 0.25em, table(columns: 3, align: (center, right, right), stroke: 0.5pt, $a$, $b$, $c$));"),
    ("(table)", "#box(baseline: 50% - 0.25em, table(columns: 1, align: (left,), stroke: 0.5pt));"),
    ("(ty-judge T-Var ((subscript x i)) (+ x y))", "display(frac(x_(i), x + y) thick \"T-Var\")"),
    ("(ty-judge \"T-App\" ((+ a b) (+ c d)) (frac a b))", "display(frac(a + b wide c + d, frac(a, b)) thick \"T-App\")"),
    ("(ty-judge R () c)", "display(frac(\"\", c) thick \"R\")"),
    ("(bb R)", "bb(R)"),
    ("(bb (+ a b))", "bb(a + b)"),
    ("(cal L)", "cal(L)"),
    ("(cal (subscript F n))", "cal(F_(n))"),
    ("(frak g)", "frak(g)"),
    ("(bold v)", "upright(bold(v))"),
    ("(bold gen)", "upright(bold(\"gen\"))"),
    ("(rm d)", "upright(d)"),
    ("(cases (x (text if x is positive)) (0 (text otherwise)))", "cases(& x && quad \"if x is positive\", & 0 && quad \"otherwise\")"),
    ("(cases (a b) (c))", "cases(& a && quad b, & c)"),
];

#[test]
fn keyword_outputs() {
    shows(OUTPUTS);
}

#[test]
fn every_keyword_has_an_exact_output() {
    for keyword in registry() {
        assert!(
            OUTPUTS.iter().any(|(src, _)| {
                let head = read(src).head().map(|h| h.as_str().to_owned());
                head.is_some_and(|h| keyword.names().any(|n| n == h))
            }),
            "`{}` has no exact-output test",
            keyword.name
        );
    }
}

// --- Atoms and dispatch ----------------------------------------------------------

#[test]
fn atoms() {
    shows(&[
        ("3.14", "3.14"),
        ("1e-9", "1e-9"),
        ("-2", "-2"),
        ("x", "x"),
        ("gen", "\"gen\""),
        ("x_1", "\"x_1\""),
        ("<>", "\\<\\>"),
        ("|", "\\|"),
        ("\"hello world\"", "\"hello world\""),
        ("()", "\"\""),
        // Typst reads `e2` as one name.
        ("1e2", "1e 2"),
        ("-3.5E+7", "-3.5E+7"),
        ("2.5e10", "2.5e 10"),
        // Primes in a name stay in it.
        ("f'", "\"f'\""),
        ("->", "\\-\\>"),
    ]);
}

#[test]
fn unicode_names() {
    shows(&[
        ("α", "α"),
        ("(+ π a)", "π + a"),
    ]);
}

#[test]
fn reader_error_node() {
    let mut diags = Diags::new();
    let out = crate::to_typst(&Node::error(Span::DUMMY), &mut diags);
    assert_eq!(out, "\"[error]\"");
    assert!(diags.is_empty(), "the reader already reported it");
}

#[test]
fn function_application() {
    shows(&[
        ("(f x)", "f(x)"),
        ("(gen (G) t)", "\"gen\"(G, t)"),
        ("(G)", "G"),
        ("((subscript f 1) x)", "f_(1)(x)"),
        ("((+ f g) x)", "(f + g)(x)"),
        ("((+ f g))", "f + g"),
        ("(f ())", "f(\"\")"),
        ("(f (frac 1 2) y)", "f(frac(1, 2), y)"),
        ("(f x y z)", "f(x, y, z)"),
        ("(Gamma x)", "Γ(x)"),
        // A name spelled like a Typst function is a string, never a call.
        ("(abs2 x)", "\"abs2\"(x)"),
        ("(sqrt2 x)", "\"sqrt2\"(x)"),
        ("(cancel x)", "\"cancel\"(x)"),
    ]);
}

#[test]
fn bare_keyword_without_a_sign() {
    let src = "(f frac)";
    let (out, diags) = render(src);
    assert_eq!(out, "f(\"[error: 'frac' needs arguments]\")");
    let [diag] = diags.as_slice() else { panic!("{diags:?}") };
    assert_eq!(diag.code, DiagCode::BareKeyword);
    assert_eq!(diag.severity, Severity::Error);
    assert_eq!(diag.span, read(src).args()[0].span);
    assert_eq!(diag.help.as_deref(), Some("write it as (frac num den)"));

    let (out, diags) = render("(frac)");
    assert!(out.starts_with("\"[error:"), "{out}");
    assert_eq!(diags.as_slice()[0].code, DiagCode::BareKeyword);
}

#[test]
fn zero_argument_calls_are_the_bare_keyword() {
    shows(&[
        ("(in)", "∈"),
        ("(arrow)", "→"),
        ("(forall)", "∀"),
        ("(partial)", "∂"),
        ("(neq)", "≠"),
        ("(+)", "+"),
        ("(prime)", "\"\"'"),
        ("(^ (neq) 2)", "≠^(2)"),
        ("(* a (+))", "a × +"),
        ("(set)", "{}"),
    ]);
}

#[test]
fn did_you_mean() {
    let src = "(intgral f x)";
    let (out, diags) = render(src);
    assert_eq!(out, "\"intgral\"(f, x)", "still rendered, as a function application");
    let [diag] = diags.as_slice() else { panic!("{diags:?}") };
    assert_eq!(diag.code, DiagCode::UnknownForm);
    assert_eq!(diag.severity, Severity::Hint);
    assert_eq!(diag.span, read(src).as_list().unwrap()[0].span);
    assert_eq!(diag.help.as_deref(), Some("did you mean `integral`?"));
}

#[test]
fn errors_stay_local() {
    let (out, diags) = render("(+ (frac 1) x)");
    assert_eq!(out, "\"[error: 'frac' is missing its 'den' argument]\" + x");
    assert_eq!(diags.len(), 1);
    assert_eq!(diags.as_slice()[0].code, DiagCode::Arity);

    let (out, diags) = with(|o| o.error(mazer_syntax::Diag::error(DiagCode::Other, Span::DUMMY, "a \"b\" \\ c")));
    assert_eq!(out, "\"[error: a \\\"b\\\" \\\\ c]\"");
    assert_eq!(diags.as_slice()[0].message, "a \"b\" \\ c");
}

/// The same diagnostics `MathML` gives, for the same inputs, including every
/// example: Typst has no target-specific warnings.
#[test]
fn same_diagnostics_as_mathml() {
    let examples = registry().iter().flat_map(|k| k.examples.iter().copied());
    for src in [
        "(+ (frac 1) (intgral f x) frac (sin 1 2))",
        "(table (style bogus) (row a b))",
        "(cases (a b c))",
        "(frac 1 2 3)",
        "(farc 1 2)",
        "(f x)",
        "(min a b)",
        "(sinh x)",
        "(Laplace f)",
        "(integral 0 1 (f x) x)",
        "(bb (+ a b))",
    ]
    .into_iter()
    .chain(examples)
    {
        let node = read(src);
        let (mut math, mut typ) = (Diags::new(), Diags::new());
        crate::to_mathml(&node, &mut math);
        crate::to_typst(&node, &mut typ);
        assert_eq!(math, typ, "{src}");
    }
}

#[test]
fn keyword_without_an_emitter_is_unsupported() {
    without_emitters(|| {
        let src = "(f (ty-judge T () c))";
        let (out, diags) = render(src);
        assert_eq!(out, "f(\"[error: 'ty-judge' has no Typst output yet]\")");
        let [diag] = diags.as_slice() else { panic!("{diags:?}") };
        assert_eq!(diag.code, DiagCode::UnsupportedTarget);
        assert_eq!(diag.span, read(src).args()[0].span);
        assert_eq!(diag.message, "`ty-judge` has no Typst output yet");

        // Arity is checked first.
        let (_, diags) = render("(frac 1)");
        assert_eq!(diags.as_slice()[0].code, DiagCode::Arity);
        // A bare sign needs no emitter.
        assert_eq!(typst("integral"), "∫");
    });
}

// --- Escaping and spacing -------------------------------------------------------

#[test]
fn text_is_escaped() {
    let (out, _) = with(|o| o.text("\\ \" $ # _ ^ / & @ < > ` ' ;"));
    assert_eq!(out, "\\\\ \\\" $ # _ ^ / & @ < > ` ' ;");
    let (out, _) = with(|o| o.text("a\nb\tc\u{7}d"));
    assert_eq!(out, "a b cd");
    shows(&[
        ("\"100% of $5 #1 {x} a_b\"", "\"100% of $5 #1 {x} a_b\""),
        ("(text \"a & b\" c_d)", "\"a & b c_d\""),
        ("\"back\\\\slash ^ ~\"", "\"back\\\\slash ^ ~\""),
        ("(text)", "\"\""),
        // Names with special characters stay valid.
        ("a%b", "\"a%b\""),
        ("(bold a#b)", "upright(bold(\"a#b\"))"),
        // A name of symbols is escaped character by character.
        ("#", "\\#"),
        ("$", "\\$"),
        ("//", "\\/\\/"),
        ("@x", "\"@x\""),
        ("&", "\\&"),
        ("_", "\\_"),
        ("^x", "\"^x\""),
        ("^^", "\\^\\^"),
        (",", "\\,"),
        ("(quote .)", "\\."),
        ("(f , x)", "f(\\,, x)"),
    ]);
}

#[test]
fn tokens_never_fuse() {
    let (out, _) = with(|o| {
        o.raw("x");
        o.raw("thin");
        o.raw("2");
        o.raw("-");
        o.raw(">");
        o.raw("(");
        o.raw("a");
        o.raw("|");
        o.raw("]");
    });
    assert_eq!(out, "x thin 2- >(a| ]");
    shows(&[
        ("(integral f x)", "∫ f dif x"),
        ("(forall x P)", "∀x. thin P"),
        ("(not p)", "¬p"),
        ("(* a (forall x P))", "a × (∀x. thin P)"),
        ("(floor x)", "floor(x)"),
        ("(+ tau x)", "τ + x"),
        ("(jux tau x)", "τ thin x"),
        ("(f tau x)", "f(τ, x)"),
        ("(sin tau)", "sin(τ)"),
        ("(jux 2 3)", "2 thin 3"),
        ("(- >)", "- >"),
        ("(jux tau x2)", "τ thin \"x2\""),
        ("(integral f t)", "∫ f dif t"),
    ]);
}

#[test]
fn building_blocks() {
    let (out, _) = with(|o| {
        o.frac(&read("a"), &read("(+ b c)"));
        o.raw(" ");
        o.sub(&read("x"), &read("i"));
        o.raw(" ");
        o.sup(&read("x"), &read("(+ n 1)"));
        o.raw(" ");
        o.group(|o| o.raw("z"));
        o.raw(" ");
        o.fence("[", ")", |o| o.raw("t"));
        o.fence("", "|", |o| o.raw("t"));
        o.fence("{", "", |o| o.raw("t"));
        o.fence("\u{230a}", "\u{230b}", |o| o.raw("t"));
    });
    assert_eq!(out, "frac(a, b + c) x_(i) x^(n + 1) (z) lr(\\[t\\))lr(t|)lr(\\{t)lr(\\⌊t\\⌋)");
    // A base that is not an atom is parenthesised; a script on a script of the
    // same kind is grouped, so it attaches to the whole.
    shows(&[
        ("(subscript (subscript x i) j)", "class(\"normal\", x_(i))_(j)"),
        ("(superscript (superscript x i) j)", "(x^(i))^(j)"),
        ("(subscript (superscript x i) j)", "(x^(i))_(j)"),
        ("(superscript (subscript x i) j)", "x_(i)^(j)"),
    ]);
}

// --- Parentheses, mirroring `mathml.rs` ------------------------------------------

#[test]
fn font_variants_hold_together_like_their_argument() {
    shows(&[
        ("(- (rm (+ a b)))", "-(upright(a + b))"),
        ("(* c (bold (+ a b)))", "c × (upright(bold(a + b)))"),
        ("(- (bb X))", "-bb(X)"),
        ("(^ (bold x) 2)", "upright(bold(x))^(2)"),
        ("(* (sum a n) (rm b))", "(∑_(n) a) × upright(b)"),
        // Typst can set a sum in any alphabet, so unlike LaTeX there is no
        // warning, and the sum still holds together like one.
        ("(^ (bb (+ a b)) 2)", "(bb(a + b))^(2)"),
        ("(fact (cal (* a b)))", "(cal(a × b))!"),
        ("(sum (bb (+ a b)) n)", "∑_(n) (bb(a + b))"),
        ("(+ a (bb -2))", "a + (bb(-2))"),
    ]);
}

#[test]
fn zero_argument_application_takes_its_heads_level() {
    shows(&[
        ("(* a ((+ b c)))", "a × (b + c)"),
        ("(^ (funcapp (+ f g)) 2)", "(f + g)^(2)"),
        ("(+ a ((* b c)))", "a + b × c"),
        ("(^ ((Gamma)) 2)", "Γ^(2)"),
        ("(^ ((+ f g) x) 2)", "(f + g)(x)^(2)"),
    ]);
}

#[test]
fn prime_with_count_zero_is_not_there() {
    shows(&[
        ("(^ (prime (+ a b) 0) 2)", "(a + b)^(2)"),
        ("(- (prime (+ a b) 0))", "-(a + b)"),
        ("(prime (prime f 0))", "f'"),
    ]);
}

#[test]
fn postfix_operands() {
    shows(&[
        ("(fact (fact n))", "(n!)!"),
        ("(prime (fact n))", "n!'"),
        ("(prime (prime f))", "f''"),
        ("(fact (* a b))", "(a × b)!"),
    ]);
}

#[test]
fn big_operators_and_products() {
    shows(&[
        ("(* (sum a n) b)", "(∑_(n) a) × b"),
        ("(* b (sum a n))", "b × ∑_(n) a"),
        ("(* 2 (sum a n) b)", "2 × (∑_(n) a) × b"),
        ("(^ (derivative f x) 2)", "(frac(upright(d), upright(d)x)f)^(2)"),
        ("(- (frac a b))", "-frac(a, b)"),
    ]);
}

#[test]
fn quantifier_inside_and() {
    shows(&[
        ("(and (forall x (= x y)) p)", "(∀x. thin x = y) ∧ p"),
        ("(and p (forall x (= x y)))", "p ∧ (∀x. thin x = y)"),
        ("(and (exists x (< x y)) (forall z (in z S)))", "(∃x. thin x < y) ∧ (∀z. thin z ∈ S)"),
    ]);
}

#[test]
fn accents_and_primes_as_script_bases() {
    shows(&[
        ("(^ (hat x) 2)", "hat(x)^(2)"),
        ("(^ (bar x) 2)", "macron(x)^(2)"),
        ("(subscript (hat x) i)", "hat(x)_(i)"),
        ("(subscript (bar x) i)", "macron(x)_(i)"),
        ("(^ (prime f) 2)", "(f')^(2)"),
        ("(subscript (prime f) i)", "(f')_(i)"),
    ]);
}

#[test]
fn text_and_fonts_as_operands() {
    shows(&[
        ("(+ (text hi) a)", "\"hi\" + a"),
        ("(* (text hi) a)", "\"hi\" × a"),
        ("(^ (text hi) 2)", "\"hi\"^(2)"),
        ("(+ (bb R) a)", "bb(R) + a"),
        ("(* (bb R) a)", "bb(R) × a"),
        ("(^ (bb R) 2)", "bb(R)^(2)"),
    ]);
}

#[test]
fn grids_hold_any_expression_in_a_cell() {
    shows(&[
        ("(cases ((+ a b) (text if p)) ((frac a b) q) ((- x) r))", "cases(& a + b && quad \"if p\", & frac(a, b) && quad q, & -x && quad r)"),
        ("(mat ((+ a b) (frac a b)) ((- x) c))", "mat(a + b, frac(a, b); -x, c)"),
        ("(table (row (+ a b) (frac a b) (- x)))", "#box(baseline: 50% - 0.25em, table(columns: 3, align: (left, left, left), stroke: 0.5pt, $a + b$, $frac(a, b)$, $-x$));"),
        ("(table (header (+ a b) (- x)) (row (frac a b) c))", "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, left), stroke: 0.5pt, $upright(bold(a + b))$, $upright(bold(-x))$, $frac(a, b)$, $c$));"),
        // Commas and semicolons inside a cell are inside brackets, so they
        // never split it.
        ("(mat ((f x y) (set a b)) (c d))", "mat(f(x, y), {a, b}; c, d)"),
        ("(cases ((f x y) (set a b)))", "cases(& f(x, y) && quad {a, b})"),
    ]);
}

#[test]
fn logic_levels() {
    shows(&[
        ("(and (or a b) c)", "(a ∨ b) ∧ c"),
        ("(and c (or a b))", "c ∧ (a ∨ b)"),
        ("(or (and a b) c)", "a ∧ b ∨ c"),
        ("(and (and a b) c)", "a ∧ b ∧ c"),
        ("(implies (implies a b) c)", "(a ⟹ b) ⟹ c"),
        ("(implies a (implies b c))", "a ⟹ (b ⟹ c)"),
        ("(iff (implies a b) c)", "(a ⟹ b) ⟺ c"),
        ("(implies (or a b) (and c d))", "a ∨ b ⟹ c ∧ d"),
        ("(and (= a b) c)", "a = b ∧ c"),
        ("(and (not a) b)", "¬a ∧ b"),
        ("(not (and a b))", "¬(a ∧ b)"),
        ("(not (not p))", "¬¬p"),
        ("(not (= x y))", "¬x = y"),
        ("(= (not a) b)", "(¬a) = b"),
        ("(= a b c)", "a = b = c"),
        ("(= (= a b) c)", "(a = b) = c"),
    ]);
}

#[test]
fn quantifiers() {
    shows(&[
        ("(forall x (implies P Q))", "∀x. thin P ⟹ Q"),
        ("(forall x (exists y (and P Q)))", "∀x. thin ∃y. thin P ∧ Q"),
        ("(and (forall x P) Q)", "(∀x. thin P) ∧ Q"),
        ("(and Q (exists x P))", "Q ∧ (∃x. thin P)"),
        ("(implies (exists x P) Q)", "(∃x. thin P) ⟹ Q"),
        ("(not (forall x P))", "¬(∀x. thin P)"),
    ]);
}

#[test]
fn signs() {
    shows(&[
        ("(+ a -2)", "a + (-2)"),
        ("(+ -2)", "+(-2)"),
        ("(+ (+ a))", "+(+a)"),
        ("(- a -2)", "a - (-2)"),
        ("(- (- x))", "-(-x)"),
        ("(jux a (- b))", "a thin (-b)"),
        ("(* a -2)", "a × (-2)"),
        ("(+ -2 a)", "-2 + a"),
        ("(- (- a) b)", "-a - b"),
        ("(* -s t)", "-s × t"),
        ("(jux -2 x)", "-2 thin x"),
        ("(= x -2)", "x = -2"),
        ("(= y (- x))", "y = -x"),
        ("(+ b (+ -2 a))", "b + (-2 + a)"),
        ("(+ b (* -2 a))", "b + (-2 × a)"),
        ("(- (* -2 a))", "-(-2 × a)"),
        ("(- (* a b))", "-a × b"),
        ("(- (+ a b))", "-(a + b)"),
        ("(* (- a) b)", "-a × b"),
        ("(^ (- a) 2)", "(-a)^(2)"),
        ("(^ -2 2)", "(-2)^(2)"),
        ("(- a (- b c))", "a - (b - c)"),
        ("(- (- a b) c)", "a - b - c"),
        ("(- a (+ b c))", "a - (b + c)"),
    ]);
}

#[test]
fn big_operator_parentheses() {
    shows(&[
        ("(subscript (integral f x) 2)", "(∫ f dif x)_(2)"),
        ("(jux (sum a n) b)", "(∑_(n) a) thin b"),
        ("(jux b (sum a n))", "b thin ∑_(n) a"),
        ("(* (* b (sum a n)) c)", "(b × ∑_(n) a) × c"),
        ("(* (- (sum a n)) b)", "(-∑_(n) a) × b"),
        ("(+ (sum a n) b)", "∑_(n) a + b"),
        ("(+ b (sum a n))", "b + ∑_(n) a"),
        ("(- (sum a n))", "-∑_(n) a"),
        ("(sum (+ a b) n)", "∑_(n) (a + b)"),
        ("(sum (- a) n)", "∑_(n) (-a)"),
        ("(sum (* a b) n)", "∑_(n) a × b"),
        ("(sum (sum a m) n)", "∑_(n) ∑_(m) a"),
        ("(integral (sum a n) x)", "∫ ∑_(n) a dif x"),
        ("(integral (- f) x)", "∫ (-f) dif x"),
        ("(^ (sum a n) 2)", "(∑_(n) a)^(2)"),
        ("(fact (sum a n))", "(∑_(n) a)!"),
    ]);
}

#[test]
fn postfix_and_scripts() {
    shows(&[
        ("(^ (fact n) 2)", "(n!)^(2)"),
        ("(fact (^ x 2))", "(x^(2))!"),
        ("(fact (+ n 1))", "(n + 1)!"),
        ("(fact (- n))", "(-n)!"),
        ("(fact (subscript x i))", "class(\"normal\", x_(i))!"),
        ("(prime (^ x 2))", "(x^(2))'"),
        ("(^ (^ x 2) 3)", "(x^(2))^(3)"),
        ("(^ (subscript x i) 2)", "x_(i)^(2)"),
        ("(subscript (^ x 2) i)", "(x^(2))_(i)"),
        ("(^ (frac a b) 2)", "(frac(a, b))^(2)"),
        ("(subscript (frac a b) i)", "(frac(a, b))_(i)"),
        ("(fact (frac a b))", "(frac(a, b))!"),
        ("(* (frac a b) c)", "frac(a, b) × c"),
    ]);
}

#[test]
fn application_heads() {
    shows(&[
        ("((+ f g) x)", "(f + g)(x)"),
        ("((prime f) x)", "f'(x)"),
        ("((^ f -1) x)", "f^(-1)(x)"),
        ("((frac a b) x)", "(frac(a, b))(x)"),
        ("((subscript f 1) x)", "f_(1)(x)"),
        // A code expression is ended with `;`, so the arguments do not call it.
        ("((box x) y)", "#box(stroke: 0.5pt, inset: 0.25em, text(top-edge: \"bounds\", bottom-edge: \"bounds\", $display(x)$));(y)"),
    ]);
}

#[test]
fn quote_is_transparent() {
    shows(&[
        ("(* (quote (+ a b)) c)", "(a + b) × c"),
        ("(+ a '-2)", "a + (-2)"),
    ]);
}

#[test]
fn table_directives_are_never_applications() {
    let (out, diags) = render("(table (align right) (style bogus) (row a b))");
    assert_eq!(
        out,
        "#box(baseline: 50% - 0.25em, table(columns: 2, align: (right, right), stroke: 0.5pt, $a$, $b$));"
    );
    let [diag] = diags.as_slice() else { panic!("{diags:?}") };
    assert_eq!(diag.severity, Severity::Warning);
    // The last alignment repeats; unknown words are left-aligned.
    shows(&[
        ("(table (align right left) (a b c))", "#box(baseline: 50% - 0.25em, table(columns: 3, align: (right, left, left), stroke: 0.5pt, $a$, $b$, $c$));"),
        ("(table (style plain) (align wobble) (a b))", "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, left), stroke: none, $a$, $b$));"),
        // A short row is padded, so the next row does not move up into it.
        (
            "(table (row a) (row b c))",
            "#box(baseline: 50% - 0.25em, table(columns: 2, align: (left, left), stroke: 0.5pt, $a$, [], $b$, $c$));",
        ),
    ]);
}

#[test]
fn directive_lists_in_grids() {
    // `mat` rows that look like keyword calls are cells, not calls.
    assert_eq!(typst("(mat (a b))"), "mat(a, b)");
    let (out, diags) = render("(cases (a b c))");
    assert_eq!(out, "cases(& a && quad b)");
    assert_eq!(diags.as_slice()[0].severity, Severity::Warning);
    // An empty row keeps its place.
    assert_eq!(typst("(mat (a) () (b))"), "mat(a; \"\"; b)");
    assert_eq!(typst("(det)"), "mat(delim: \"|\")");
}

// --- Typst specifics ------------------------------------------------------------

#[test]
fn typed_glyphs() {
    shows(&[
        ("∞", "∞"),
        ("→", "→"),
        ("⊢", "⊢"),
        ("αβ", "\"αβ\""),
        ("(jux ∞ → ⊢ αβ)", "∞ thin → thin ⊢ thin \"αβ\""),
        ("aαb", "\"aαb\""),
        ("αx", "\"αx\""),
        ("é", "é"),
        ("aéèb", "\"aéèb\""),
        // A symbol that is not in the table might be a delimiter: escaped.
        ("☃", "\\☃"),
        ("(+ ∞ ☃)", "∞ + \\☃"),
        ("(bold α)", "upright(bold(α))"),
        ("(rm αβ)", "upright(\"αβ\")"),
    ]);
}

#[test]
fn root_index() {
    shows(&[
        ("(root (bracket y) x)", "root([y], x)"),
        ("(root (root 3 a) b)", "root(root(3, a), b)"),
        ("(root 3 x)", "root(3, x)"),
    ]);
}

/// A prime, `!` or script after something that ends in a script would attach
/// to that script in Typst, so the base is grouped.
#[test]
fn nothing_attaches_to_a_trailing_script() {
    shows(&[
        ("(prime (prime f k))", "class(\"normal\", f^((k)))'"),
        ("(prime (prime f k) 2)", "class(\"normal\", f^((k)))''"),
        ("(prime (prime f) k)", "f'^((k))"),
        ("(prime (prime f))", "f''"),
        ("(prime (superscript f 2))", "(f^(2))'"),
        ("(fact (subscript x i))", "class(\"normal\", x_(i))!"),
        ("(prime (subscript x i))", "class(\"normal\", x_(i))'"),
        ("(prime (subscript x \"a)\"))", "class(\"normal\", x_(\"a)\"))'"),
        ("(prime (subscript x |))", "class(\"normal\", x_(\\|))'"),
        ("(prime (evalat f x 0))", "class(\"normal\", lr(f|)_(x=0))'"),
        // A product is parenthesised anyway.
        ("(prime (jux a (subscript x i)))", "(a thin x_(i))'"),
        // Parentheses that are not a script group need nothing.
        ("(prime (paren x))", "(x)'"),
        ("(fact (f x))", "f(x)!"),
        ("(subscript (lim x 0) 2)", "class(\"normal\", lim_(x → 0))_(2)"),
        // The bare sign, as a body or a base.
        ("(sum prime n)", "∑_(n) \"\"'"),
        ("(integral prime x)", "∫ \"\"' dif x"),
        ("(^ prime 2)", "\"\"'^(2)"),
        ("(prime prime)", "\"\"''"),
    ]);
}

#[test]
fn every_font_sets_anything() {
    shows(&[
        ("(bb R)", "bb(R)"),
        ("(cal L)", "cal(L)"),
        ("(frak g)", "frak(g)"),
        ("(frak G)", "frak(G)"),
        ("(bold (+ a b))", "upright(bold(a + b))"),
        ("(bold 1)", "upright(bold(1))"),
        ("(rm (+ a b))", "upright(a + b)"),
        ("(rm 12)", "upright(12)"),
        ("(bb (+ a b))", "bb(a + b)"),
        ("(bb 1)", "bb(1)"),
        ("(bb a)", "bb(a)"),
        ("(bb RR)", "bb(\"RR\")"),
        ("(cal (subscript F n))", "cal(F_(n))"),
        ("(cal l)", "cal(l)"),
        ("(cal 2)", "cal(2)"),
        ("(frak (+ a b))", "frak(a + b)"),
        ("(frak 1)", "frak(1)"),
        ("(bb Reals)", "bb(ℝ)"),
        // A keyword's name inside a font is the name.
        ("(rm integral)", "upright(\"integral\")"),
        ("(bold 1e2)", "upright(bold(1e 2))"),
    ]);
}

#[test]
fn wide_matrices_need_nothing_special() {
    let row = |n: usize| format!("({})", (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join(" "));
    let out = typst(&format!("(mat {} (1 2))", row(11)));
    assert_eq!(out, "mat(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11; 1, 2)");
    assert_sane("wide mat", &out);
}

#[test]
fn ends_in_script() {
    for (s, sub, sup) in [
        ("x_(i)", true, false),
        ("x^(2)", false, true),
        ("x_(f(a))", true, false),
        ("x_(i)'", false, false),
        ("(x)", false, false),
        ("x\\_(i)", false, false),
        ("x\\\\_(i)", true, false),
        ("x_(\")\")", true, false),
        ("x_(\\))", true, false),
        ("x\\)", false, false),
        ("lr(f|)_(x=0)", true, false),
        ("f(x)", false, false),
    ] {
        assert_eq!(signs::ends_in_script(s, b'_'), sub, "{s}");
        assert_eq!(signs::ends_in_script(s, b'^'), sup, "{s}");
    }
}

/// Writes one `.typ` document with every example of every keyword (and every
/// exact output, every display name and a few hard cases), each as a display
/// equation and inline, to the path in `MAZER_TYPST_OUT`. Run by hand, then
/// compile the file with the Typst CLI (0.15):
///
/// ```text
/// MAZER_TYPST_OUT=/tmp/all.typ cargo test -p mazer-math --features typst \
///     write_all_examples_typ -- --ignored
/// typst compile /tmp/all.typ
/// ```
#[test]
#[ignore = "writes a file; run by hand"]
fn write_all_examples_typ() {
    let Ok(path) = std::env::var("MAZER_TYPST_OUT") else {
        panic!("set MAZER_TYPST_OUT to the .typ file to write");
    };
    let mut doc = String::from("#set page(width: 16cm, height: auto, margin: 1cm)\n");
    let mut push = |src: &str| {
        let (out, _) = render(src);
        let _ = writeln!(doc, "// {}\n$ {out} $\nInline: $x + {out}$.\n", src.replace('\n', " "));
    };
    for keyword in registry() {
        for src in &keyword.examples {
            push(src);
        }
    }
    for (src, _) in OUTPUTS {
        push(src);
    }
    for display in display_names() {
        push(display.name);
        push(&format!("(frac {} (f {} x))", display.name, display.name));
        push(display.unicode);
    }
    for keyword in registry() {
        for name in keyword.names() {
            push(name);
            push(&format!("(f {name} x)"));
            push(&format!("(frac {name} (* a {name}))"));
        }
    }
    for src in [
        "(subscript (subscript x i) j)",
        "(superscript (superscript x i) j)",
        "(subscript (lim x 0) 2)",
        "\"100% of $5 #1 {x} a_b < c\"",
        "(* (sum a n) (- (integral f x 0 1)) (forall y p))",
        "(f (ty-judge T ((in x S) (= a b)) c) x_1 a%b)",
        "(jux \u{221e} \u{2192} \u{22a2} \u{3b1}\u{3b2} \u{2603} \u{27e8})",
        "(root (bracket y) x)",
        "(prime (prime f k))",
        "(prime (subscript x i))",
        "(fact (subscript x i))",
        "(sum prime n)",
        "(^ prime 2)",
        "(prime prime)",
        "(bb (+ a b))",
        "(mat (1 2 3 4 5 6 7 8 9 10 11) (1 2))",
        "(mat ((box x) (table (row a b))) ((f x y) (set a b)))",
        "(subscript (box x) i)",
        "((box x) y)",
        "(cases ((frac a b) (text if p)) ((box x) (table (header a) (row b))))",
        "(- >)",
        "(jux - > < = ! : . | ~ [ ])",
        "(jux # $ & @ / \\\\ ^^ _ , ` % x' x'' f\"s\")",
        "(jux 1e2 -3.5E+7 x2 abs sqrt frac2)",
        "(f (forall x_1 (= x_1 -2)) (exists (subscript x i) p))",
        "(derivative (text speed) t)",
        "(dd \"abc\" \"t\")",
        "(integral (text area) \"t\")",
    ] {
        push(src);
    }
    std::fs::write(path, doc).expect("write the .typ file");
}
