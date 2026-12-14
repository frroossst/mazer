---
name: mazer-math
description: Write maths in replies as mazer `(show …)` forms, which mazer-terminal draws as typeset equations in place. Use whenever the session says the terminal renders mazer (the MAZER_TERMINAL environment variable is set, or a session note says so) and a reply contains any formula, equation, derivation, integral, sum, limit, matrix or symbolic expression; also when the user asks for mazer notation or a `.zr` note. Do not use mazer forms when MAZER_TERMINAL is unset, since an ordinary terminal shows them as raw Lisp.
---

# Writing maths for mazer-terminal

mazer-terminal finds `(show EXPR)` in the text on screen and draws it as an
equation. `EXPR` is mazer, a prefix (Lisp-style) maths notation. Only use
this when the terminal renders it: `MAZER_TERMINAL` is non-empty (check with
`echo "$MAZER_TERMINAL"` if no session note told you). Anywhere else, write
maths the usual way.

## Placing equations

- **Inline:** put the form inside the sentence: `the area is (show (frac 1 2))
  square units`. Keep inline forms short; one that the terminal wraps onto a
  second line is shown as raw source. Put anything long on its own line.
- **Displayed:** put the form alone on its own line, with a blank line before
  and after. Indentation is fine. The terminal gives the row the height the
  equation needs.
- Write forms as plain text: **not** in backticks or code blocks, and one
  form per `show`. Never break a form across lines yourself.
- A form with any error is shown to the user as raw source, so check forms
  you are unsure of (below).

## Syntax in five rules

1. A call is `(keyword arg arg …)`; nesting is by parentheses:
   `(frac (fact n) (^ k (+ n 1)))` is n!/kⁿ⁺¹.
2. Numbers and names are bare: `2`, `3.5`, `x`, `theta`, `infinity`, `pi`,
   `hbar`, `nabla`. Greek letters and common symbols are spelled by name
   (the full list is in `reference.md` under "display name"). A multi-letter
   name that is not a known symbol is shown upright as a word, so use single
   letters with subscripts for variables: `(subscript x 1)`, not `x1`.
3. A list headed by a name that is not a keyword is function application:
   `(f x)` is f(x), `(g x y)` is g(x, y).
4. **Write `mul`, not `*`**, and avoid `_` in names: the reply is markdown,
   and `*` or `_` can turn into italics before the terminal sees the form.
   `(mul a b)` shows a × b. For implicit multiplication (no sign), use
   `jux`: `(jux 2 pi r)` is 2πr, `(jux k r)` is kr.
5. `(- x)` is negation, `(- a b)` subtraction; `(text words …)` is upright
   text inside a formula, e.g. `(text if)`.

## The keywords you will need most

| Write | Shows |
| --- | --- |
| `(+ a b c)`, `(- a b)`, `(mul a b)`, `(jux a b)`, `(/ a b)` | a+b+c, a−b, a×b, ab, a/b |
| `(frac a b)`, `(^ x 2)`, `(subscript x i)`, `(sqrt x)`, `(root 3 x)` | fraction, power, subscript, roots |
| `(= a b)`, `(!= a b)`, `(< a b)`, `(<= a b)`, `(approx a b)` | relations; `=` and `<` chain: `(< 0 x 1)` |
| `(integral body var lower upper)` | ∫ with optional bounds; `(integral (sin x) x)` |
| `(sum body var lower upper)`, `(prod …)` | Σ, Π with optional bounds |
| `(lim var approach body)` | `(lim x 0 (frac (sin x) x))` |
| `(derivative body var [order])`, `(dd y x)`, `(partial body var)` | d/dx f, dy/dx, ∂ |
| `(sin x)`, `(ln x)`, `(exp x)`, `(log a b)`, `(abs x)`, `(fact n)`, `(binom n k)` | functions |
| `(paren x)`, `(bracket x)`, `(brace x)` | explicit grouping |
| `(vec a b c)`, `(mat (a b) (c d))`, `(det (a b) (c d))` | vectors, matrices |
| `(cases (expr cond) (expr cond))` | piecewise |
| `(set a b)`, `(in x S)`, `(subset A B)`, `(union A B)`, `(forall x p)`, `(implies p q)` | sets and logic |
| `(hat x)`, `(bar x)`, `(dot x)`, `(arrow x)`, `(prime f)`, `(bb R)`, `(cal L)` | accents and fonts |

Parentheses are added where precedence needs them, so write the structure,
not the brackets: `(mul (+ a b) c)` already shows (a + b) × c.

## When unsure

- Look a keyword up: `mazer query <word>` (argument order, docs, examples).
  `mazer query --all` lists everything; `reference.md` next to this file is
  that list.
- Check forms before sending them:

  ```sh
  printf '%s\n' '(show (integral (exp (- (^ x 2))) x (- infinity) infinity))' | mazer - --check
  ```

  No output and exit 0 means it renders; otherwise the error says what is
  wrong and the `help:` line shows the keyword's arguments.

## Example reply

```
Substitute u = kr, so the integral becomes a Gamma function:

  (show (= (integral (jux (^ r n) (exp (- (jux k r)))) r 0 infinity) (frac (fact n) (^ k (+ n 1)))))

This holds for (show (> k 0)) and integer (show (>= n 0)).
```

(The code block above is only to show the text; in a reply, write it as
plain text.)
