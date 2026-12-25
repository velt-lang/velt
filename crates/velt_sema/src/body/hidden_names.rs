//! The names of the compiler's own locals once a body is checked. While it is checked such a name
//! holds the place in the file of what it stands for (`<chain@142939>`, of `a?.b`), which tells it
//! from any other. The file's text before the body would be in it then, and in the program made of
//! it: the finished body has the place within itself.
//!
//! A name of a count of the body's own (`<helper#3>`) needs none of this.

use velt_common::Span;

use crate::hir::LocalDef;

/// The names of `locals` that hold a place in the file, with the place within `body` in it, or as it
/// is (`<x@~12>`) for a place elsewhere (a default of another function).
pub(super) fn settle(locals: &mut [LocalDef], body: Span) {
    for l in locals {
        if let Some(name) = settled(&l.name, body) {
            l.name = name;
        }
    }
}

fn settled(name: &str, body: Span) -> Option<String> {
    let (what, rest) = name.strip_prefix('<')?.split_once('@')?;
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (at, rest) = rest.split_at(digits);
    let at: u32 = at.parse().ok()?;
    Some(match (body.lo..=body.hi).contains(&at) {
        true => format!("<{what}@{}{rest}", at - body.lo),
        false => format!("<{what}@~{at}{rest}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_the_one_within_the_body() {
        let body = Span::new(velt_common::FileId(0), 100, 200);
        for (name, now) in [
            ("<chain@130>", Some("<chain@30>")),
            ("<assign@100:index2>", Some("<assign@0:index2>")),
            ("<x@12>", Some("<x@~12>")),
            ("<helper#3>", None),
            ("<dyn>", None),
            ("chain@130", None),
            ("<x@~12>", None),
        ] {
            assert_eq!(settled(name, body).as_deref(), now, "{name}");
        }
    }
}
