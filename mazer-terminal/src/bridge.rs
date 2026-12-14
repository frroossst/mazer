//! mazer source to Typst markup, through `mazer-math`'s Typst emitter.
//!
//! The text inside `(show …)` is read as one mazer expression. Anything the
//! reader or the emitter reports as an error means the text was not meant
//! as an equation (or has a mistake), so it is left on screen as written.
//! There is no note around it, so `let`, `alias` and `macro` definitions are
//! unknown here: their names render as plain function applications.

use mazer_syntax::Diags;

pub fn to_typst(inner: &str) -> Result<String, String> {
    let mut diags = Diags::default();
    let node = mazer_syntax::reader::read_str(inner, &mut diags);
    if !diags.has_errors() {
        let typst = mazer_math::to_typst(&node, &mut diags);
        if !diags.has_errors() {
            return Ok(typst);
        }
    }
    Err(diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>().join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mazer_to_typst() {
        assert_eq!(to_typst("(frac (fact n) (^ k (+ n 1)))").unwrap(), "frac(n!, k^(n + 1))");
    }

    #[test]
    fn broken_source_is_an_error() {
        assert!(to_typst("(frac 1").is_err());
        assert!(to_typst("(frac 1 2 3 4)").is_err());
    }
}
