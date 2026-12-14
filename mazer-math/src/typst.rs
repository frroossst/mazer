//! The Typst emitter. Only compiled with the `typst` feature.
//!
//! The twin of [`crate::Latex`]: the same method names, the same dispatch
//! rules, the same bare-keyword rule, function-application rule, did-you-mean
//! hint and parenthesis rules (both share the `Prec` levels declared in the
//! keyword files), and the same diagnostics as `MathML`.
//!
//! The output is Typst math markup for Typst 0.15 with only the standard
//! library, with no surrounding `$`. The caller wraps it in `$ ... $` (display)
//! or `$...$` (inline). Conventions:
//!
//! - Glyphs are written as Unicode characters (`τ`, `≤`, `∫`), never as Typst
//!   symbol names, which change between versions. Named functions (`sin`,
//!   `lim`) and layouts (`frac`, `mat`, `cases`) use Typst's math functions.
//! - A name of more than one character is a quoted string (`"gen"`), which
//!   Typst sets upright, as `MathML` does a multi-letter `<mi>`. A bare
//!   multi-letter name would be looked up as a Typst variable or function.
//! - Scripts and the arguments of math functions are always grouped
//!   (`x^(2)`, `frac(a, b)`); Typst drops the parentheses of a script group.
//! - Whitespace is never decorative. Typst shows a space next to text (a
//!   string, a box) unless an operator or punctuation is in between, so the
//!   only spaces written are around infix operators, after commas, after big
//!   operators and around spacing words (`thin`), plus the ones that keep two
//!   tokens apart (`x thin`, `1e 2`). See [`Typst::raw`].
//! - Everything Typst would read as syntax in a name is escaped with `\`.
//! - A script, prime or `!` written after something that already ends in a
//!   script would attach to that script (`x_(i)'` is x with the subscript
//!   i′), so the base is wrapped in `class("normal", ...)`, Typst's
//!   counterpart of a TeX brace group. See `Typst::braced_operand`.
//! - Keyword definitions carry no Typst code. The emitters live in the files
//!   below and are found by the keyword's primary name in a table (see
//!   [`emitter`]); `Keyword` has no Typst field.

mod algebra;
mod calculus;
mod notation;
mod signs;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::LazyLock;

use mazer_syntax::{Diag, DiagCode, Diags, Node, NodeKind, Span, Sym};

use crate::call::{Call, try_bind};
use crate::display::display_name;
use crate::keyword::Keyword;
use crate::mathml::{Assoc, Prec, chain_needs_parens, leads_with_sign, precedence};
use crate::registry::registry;

/// A keyword's Typst emitter.
pub type TypstFn = fn(&Call<'_>, &mut Typst<'_>);

/// Every Typst emitter, by the keyword's primary name. An alias resolves to its
/// keyword through the registry, so it needs no entry of its own.
static EMITTERS: LazyLock<HashMap<&'static str, TypstFn>> = LazyLock::new(|| {
    algebra::emitters()
        .into_iter()
        .chain(calculus::emitters())
        .chain(notation::emitters())
        .collect()
});

/// The Typst emitter of `keyword`, if it has one.
#[must_use]
pub fn emitter(keyword: &Keyword) -> Option<TypstFn> {
    #[cfg(test)]
    if tests::emitters_hidden() {
        return None;
    }
    EMITTERS.get(keyword.name).copied()
}

pub struct Typst<'a> {
    pub(crate) out: String,
    pub(crate) diags: &'a mut Diags,
}

impl<'a> Typst<'a> {
    #[must_use]
    pub const fn new(diags: &'a mut Diags) -> Self {
        Self {
            out: String::new(),
            diags,
        }
    }

    #[must_use]
    pub fn finish(self) -> String {
        self.out
    }

    /// Renders any node. Same dispatch rules as [`crate::MathMl::expr`]. A
    /// keyword with no Typst emitter pushes an `UnsupportedTarget` diagnostic.
    ///
    /// - `Number` -> as written (a negative number keeps its `-`)
    /// - `Str` -> `"..."`, escaped
    /// - `Ident` -> a bare keyword's sign, else the display table, else the name
    /// - a list headed by a keyword -> bind the arguments, then that keyword's
    ///   Typst emitter
    /// - a list headed by anything else -> function application `f(x, y)`
    /// - `Error` -> `"[error]"` (the reader already reported it)
    /// - `()` -> `""`
    pub fn expr(&mut self, node: &Node) {
        match &node.kind {
            NodeKind::Number(text) => self.raw(&signs::number(text)),
            NodeKind::Str(text) => self.text_run(text),
            NodeKind::Ident(sym) => self.ident(*sym, node.span),
            NodeKind::List(items) => self.list(node, items),
            NodeKind::Error => self.marker("error", None),
        }
    }

    /// Writes raw Typst. The caller is responsible for it being valid. A space
    /// is inserted first where the two would otherwise run together: two
    /// letters or digits (`x` then `thin`, which would read as the variable
    /// `xthin`) and two characters that form a shorthand (`-` then `>`, which
    /// would read as `→`).
    pub fn raw(&mut self, typst: &str) {
        if let (Some(prev), Some(next)) = (self.out.chars().next_back(), typst.chars().next())
            && signs::would_fuse(prev, next)
        {
            self.out.push(' ');
        }
        self.out.push_str(typst);
    }

    /// Writes text escaped for inside a Typst string literal (`"..."`).
    pub fn text(&mut self, text: &str) {
        self.out.push_str(&signs::escape_string(text));
    }

    /// `( ... )`: a group, as the argument of a script.
    pub fn group(&mut self, body: impl FnOnce(&mut Self)) {
        self.out.push('(');
        body(self);
        self.out.push(')');
    }

    /// `frac(num, den)`
    pub fn frac(&mut self, num: &Node, den: &Node) {
        self.raw("frac(");
        self.expr(num);
        self.out.push_str(", ");
        self.expr(den);
        self.out.push(')');
    }

    /// `base_(script)`. A base that is not an atom (`a + b`, `-x`, `x^(2)`,
    /// `n!`, `∫ f`) is put in parentheses first; a base that already ends in
    /// a subscript is grouped so the two never nest.
    pub fn sub(&mut self, base: &Node, script: &Node) {
        self.script_base(base, b'_');
        self.subscript(script);
    }

    /// `base^(script)`; the base is treated as in [`Typst::sub`].
    pub fn sup(&mut self, base: &Node, script: &Node) {
        self.script_base(base, b'^');
        self.superscript(script);
    }

    /// Delimiters around `body`. A matched pair of `()`, `[]` or `{}` is
    /// written as it is (Typst scales matched delimiters to their content);
    /// anything else is `lr(open body close)`, with either delimiter possibly
    /// `""` (none). A delimiter is given as the character (`(`, `|`, `⌊`).
    pub fn fence(&mut self, open: &str, close: &str, body: impl FnOnce(&mut Self)) {
        if matches!((open, close), ("(", ")") | ("[", "]") | ("{", "}")) {
            self.raw(open);
            body(self);
            self.raw(close);
        } else {
            self.raw("lr(");
            self.out.push_str(&signs::delimiter(open));
            body(self);
            self.raw(&signs::delimiter(close));
            self.out.push(')');
        }
    }

    /// Pushes the diagnostic and writes a visible marker in the output.
    pub fn error(&mut self, diag: Diag) {
        self.marker("error", Some(&diag.message));
        self.diags.push(diag);
    }
}

/// Helpers for keyword emitters. Crate-internal, like the `MathMl` ones.
impl Typst<'_> {
    /// Pushes a diagnostic without writing anything.
    pub(crate) fn report(&mut self, diag: Diag) {
        self.diags.push(diag);
    }

    /// A space, unless the output is empty or already ends in one. Only for
    /// places where Typst ignores it (next to an operator, a big operator or a
    /// spacing word); see the module doc.
    pub(crate) fn space(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with(' ') {
            self.out.push(' ');
        }
    }

    /// `"..."` with the text escaped.
    pub(crate) fn text_run(&mut self, text: &str) {
        self.raw("\"");
        self.text(text);
        self.out.push('"');
    }

    /// `name(...)`, a call of a Typst math function.
    pub(crate) fn call(&mut self, name: &str, body: impl FnOnce(&mut Self)) {
        self.raw(name);
        self.out.push('(');
        body(self);
        self.out.push(')');
    }

    /// Writes a Typst code expression (`#box(...)`) and ends it with `;`, so
    /// nothing written after it (`(x)`, `.`, `[`) continues the expression.
    pub(crate) fn code(&mut self, code: &str) {
        self.raw("#");
        self.out.push_str(code);
        self.out.push(';');
    }

    /// Runs `body` and returns what it wrote as an equation for code mode
    /// (`$...$`, no inner spaces: with them Typst would make it a block).
    pub(crate) fn inline_math(&mut self, body: impl FnOnce(&mut Self)) -> String {
        let inner = self.capture(body);
        format!("${}$", inner.trim())
    }

    /// Runs `f` and returns what it wrote, leaving the output as it was.
    pub(crate) fn capture(&mut self, f: impl FnOnce(&mut Self)) -> String {
        let saved = std::mem::take(&mut self.out);
        f(self);
        std::mem::replace(&mut self.out, saved)
    }

    /// Renders `node`, in parentheses if it holds together more loosely than
    /// `min` (see [`Prec`]), or if `min` is [`Prec::Prefix`] or tighter and
    /// `node` starts with a sign (`-(-x)`, `∑ (-a)`).
    pub(crate) fn operand(&mut self, node: &Node, min: Prec) {
        let parens = precedence(node) < min || (min >= Prec::Prefix && leads_with_sign(node));
        self.parenthesised_if(parens, node);
    }

    /// An infix row `a op b op c` at level `prec`; `op` is Typst (`×`, `=`).
    /// Parenthesised exactly as [`crate::MathMl`] does.
    pub(crate) fn infix(&mut self, op: &str, prec: Prec, assoc: Assoc, operands: &[Node]) {
        let operands: Vec<&Node> = operands.iter().collect();
        self.chain(prec, assoc, &operands, op);
    }

    /// [`Typst::infix`] with exactly two operands.
    pub(crate) fn binary(&mut self, op: &str, prec: Prec, assoc: Assoc, left: &Node, right: &Node) {
        self.chain(prec, assoc, &[left, right], op);
    }

    /// Juxtaposition: the operands side by side with a thin space between
    /// them, as an associative [`Prec::Multiplicative`] row.
    pub(crate) fn juxtapose(&mut self, operands: &[Node]) {
        let operands: Vec<&Node> = operands.iter().collect();
        self.chain(Prec::Multiplicative, Assoc::Both, &operands, "thin");
    }

    /// A prefix operator followed by its operand, rendered with
    /// [`Typst::operand`] at `min`.
    pub(crate) fn prefix(&mut self, op: &str, operand: &Node, min: Prec) {
        self.raw(op);
        self.operand(operand, min);
    }

    /// A postfix operator: the operand is parenthesised unless it is an atom,
    /// and grouped if it ends in a script (`x_(i)!` would be x with the
    /// subscript i!).
    pub(crate) fn postfix(&mut self, op: &str, operand: &Node) {
        self.braced_operand(operand, Prec::Atom, b'!');
        self.raw(op);
    }

    /// A quantifier: `∀x. thin body`. The body is never parenthesised.
    pub(crate) fn binder(&mut self, sign: &str, var: &Node, body: &Node) {
        self.raw(sign);
        self.expr(var);
        self.raw(". thin ");
        self.expr(body);
    }

    /// Function application: `head(a, b, c)`. With no arguments only the head
    /// is written.
    pub(crate) fn apply(&mut self, head: impl FnOnce(&mut Self), args: &[Node]) {
        head(self);
        if !args.is_empty() {
            self.fence("(", ")", |o| o.separated(",", args));
        }
    }

    /// Function application with an expression as the function; the head is
    /// parenthesised if it is looser than a power.
    pub(crate) fn application(&mut self, head: &Node, args: &[Node]) {
        if args.is_empty() {
            self.expr(head);
        } else {
            self.apply(|o| o.operand(head, Prec::Power), args);
        }
    }

    /// The items with `sep` and a space between them.
    pub(crate) fn separated(&mut self, sep: &str, items: &[Node]) {
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.raw(sep);
                self.out.push(' ');
            }
            self.expr(item);
        }
    }

    /// A variable name: its display form if it has one (`tau` -> `τ`), a
    /// single character as it is (escaped if Typst would read it as syntax),
    /// a longer name as an upright string. Never treats the name as a keyword.
    pub(crate) fn name(&mut self, name: Sym) {
        if let Some(display) = display_name(name) {
            let glyph = signs::spell(display.unicode);
            self.raw(&glyph);
            return;
        }
        let text = name.as_str();
        if text.chars().count() > 1 && text.chars().any(char::is_alphanumeric) {
            self.text_run(text);
        } else {
            self.raw(&signs::spell(text));
        }
    }

    /// `_(script)`.
    pub(crate) fn subscript(&mut self, script: &Node) {
        self.out.push('_');
        self.group(|o| o.expr(script));
    }

    /// `^(script)`.
    pub(crate) fn superscript(&mut self, script: &Node) {
        self.out.push('^');
        self.group(|o| o.expr(script));
    }
}

/// The dispatcher's pieces.
impl Typst<'_> {
    fn ident(&mut self, name: Sym, span: Span) {
        match registry().get(name) {
            Some(keyword) => self.bare(keyword, name, span),
            None => self.name(name),
        }
    }

    /// A keyword with no arguments: its sign if it has one, else the
    /// `BareKeyword` diagnostic.
    fn bare(&mut self, keyword: &Keyword, name: Sym, span: Span) {
        if let Some(sign) = keyword.sign {
            match signs::sign(sign) {
                Some(typst) => self.raw(typst),
                None => self.text_run(sign),
            }
        } else {
            self.error(
                Diag::error(DiagCode::BareKeyword, span, format!("`{name}` needs arguments"))
                    .with_help(format!("write it as {}", keyword.signature())),
            );
        }
    }

    fn list(&mut self, node: &Node, items: &[Node]) {
        let Some((head, args)) = items.split_first() else {
            // `()`: an empty placeholder, e.g. an argument left blank on purpose.
            self.raw("\"\"");
            return;
        };
        if let Some(name) = head.as_ident() {
            if let Some(keyword) = registry().get(name) {
                // `(neq)` is `neq`; `(set)` and `(mat)` run their emitters.
                if args.is_empty() && (keyword.sign.is_some() || keyword.min_args() > 0) {
                    self.bare(keyword, name, node.span);
                    return;
                }
                match try_bind(keyword, node) {
                    Ok(call) => match emitter(keyword) {
                        Some(emit) => {
                            crate::lint::call_warnings(&call, self.diags);
                            emit(&call, self);
                        }
                        None => self.error(Diag::error(
                            DiagCode::UnsupportedTarget,
                            node.span,
                            format!("`{}` has no Typst output yet", keyword.name),
                        )),
                    },
                    Err(diag) => self.error(diag),
                }
                return;
            }
            crate::lint::unknown_head(name, head, self.diags);
        }
        self.application(head, args);
    }

    /// `"[label]"` or `"[label: message]"`, without a diagnostic.
    fn marker(&mut self, label: &str, message: Option<&str>) {
        let mut text = format!("[{label}");
        if let Some(message) = message {
            text.push_str(": ");
            text.push_str(&message.replace('`', "'"));
        }
        text.push(']');
        self.text_run(&text);
    }

    /// The operands of [`Typst::infix`] / [`Typst::juxtapose`], with `op`
    /// written between them.
    fn chain(&mut self, prec: Prec, assoc: Assoc, operands: &[&Node], op: &str) {
        if operands.is_empty() {
            self.raw("\"\"");
        }
        for (i, operand) in operands.iter().enumerate() {
            if i > 0 {
                self.out.push(' ');
                self.raw(op);
                self.out.push(' ');
            }
            let parens = chain_needs_parens(operand, i, operands.len(), prec, assoc);
            self.parenthesised_if(parens, operand);
        }
    }

    fn parenthesised_if(&mut self, parens: bool, node: &Node) {
        if parens {
            self.fence("(", ")", |o| o.expr(node));
        } else {
            self.expr(node);
        }
    }

    /// The base of a script: an atom, grouped if it already ends in a script
    /// of the same kind (`mark` is `_` or `^`).
    fn script_base(&mut self, base: &Node, mark: u8) {
        self.braced_operand(base, Prec::Atom, mark);
    }

    /// [`Typst::operand`], wrapped in `class("normal", ...)` if what the caller
    /// writes next would attach to a script the operand ends in. `mark` is
    /// what follows: `_` (a subscript, which clashes with a trailing
    /// subscript: `x_(i)_(j)` nests j inside i), `^` (likewise with a trailing
    /// superscript; `x_(i)^(j)` is fine and attaches both to x), `'` (a prime)
    /// or `!` (a factorial), which attach to a trailing script of either kind.
    pub(crate) fn braced_operand(&mut self, node: &Node, min: Prec, mark: u8) {
        let rendered = self.capture(|o| o.operand(node, min));
        let clash = match mark {
            b'_' | b'^' => signs::ends_in_script(&rendered, mark),
            _ => signs::ends_in_script(&rendered, b'_') || signs::ends_in_script(&rendered, b'^'),
        };
        if clash {
            self.raw("class(\"normal\", ");
            self.out.push_str(&rendered);
            self.out.push(')');
        } else {
            self.raw(&rendered);
        }
    }
}

/// Renders one expression to Typst math markup (no surrounding `$`).
pub fn to_typst(node: &Node, diags: &mut Diags) -> String {
    let mut out = Typst::new(diags);
    out.expr(node);
    out.finish()
}
