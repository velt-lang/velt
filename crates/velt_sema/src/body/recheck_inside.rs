//! Whether a place in the source is in one of the bodies that are checked again: what their checks
//! recorded by the place of an expression goes with them (`recheck::forget_all`). There may be
//! thousands of bodies and of such notes, so the places are kept in order, each with the one around
//! it.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::DefId;

/// Where the bodies checked again are, and the declarations within them.
pub(super) struct Inside(Nested);

/// Places of the source, which lie within one another or apart, by where they start, an outer one
/// first.
struct Nested(Vec<Place>);

struct Place {
    span: Span,
    /// Is it one of the bodies?
    own: bool,
    /// The place around it.
    outer: Option<usize>,
}

/// Is `s` within `p`?
fn within(s: &Span, p: &Span) -> bool {
    p.file == s.file && p.lo <= s.lo && s.hi <= p.hi
}

impl Nested {
    fn new(own: &[Span], declared: &[Span]) -> Nested {
        let each = |of: &[Span], own: bool| -> Vec<(Span, bool)> {
            of.iter().map(|s| (*s, own)).collect()
        };
        let mut all = each(own, true);
        all.extend(each(declared, false));
        // A body with the span of a declaration is the inner one.
        all.sort_by_key(|(s, own)| (s.file.0, s.lo, std::cmp::Reverse(s.hi), *own));
        let mut places: Vec<Place> = vec![];
        for (span, own) in all {
            let last = places.len().checked_sub(1);
            let outer = around(&places, last, &span);
            places.push(Place { span, own, outer });
        }
        Nested(places)
    }

    /// The innermost place around `s`.
    fn innermost(&self, s: &Span) -> Option<&Place> {
        let start = |p: &Place| (p.span.file.0, p.span.lo) <= (s.file.0, s.lo);
        let last = self.0.partition_point(start).checked_sub(1);
        around(&self.0, last, s).map(|i| &self.0[i])
    }
}

/// The first place around `s` from `at` outwards.
fn around(places: &[Place], mut at: Option<usize>, s: &Span) -> Option<usize> {
    while let Some(i) = at {
        if within(s, &places[i].span) {
            break;
        }
        at = places[i].outer;
    }
    at
}

/// The declarations in what is walked.
#[derive(Default)]
struct Declared(Vec<Span>);

impl<'a> velt_syntax::visit::Visit<'a> for Declared {
    fn item(&mut self, item: &'a velt_syntax::ast::Item) {
        self.0.push(item.span);
    }
}

impl Inside {
    /// Those of `defs`, which are at `own`.
    pub fn of(cx: &Ctx, defs: &[DefId], own: Vec<Span>) -> Inside {
        // A function or class declared in one is a definition of its own, whose bodies aren't checked
        // again and record nothing anew. So is what stands next to the statements of a module: the
        // function these are made spans the file (`velt_syntax::parser::script`).
        let mut declared = Declared::default();
        for &d in defs {
            match (cx.global(d), cx.try_fn(d).map(|f| f.source.get())) {
                (Some(g), _) => (g.src.init.iter())
                    .for_each(|e| velt_syntax::visit::walk_expr(e, &mut declared)),
                (_, Some(Some(crate::defs::FnSource::Decl(decl)))) => {
                    velt_syntax::visit::walk_fn(decl, &mut declared)
                }
                _ => {}
            }
        }
        let bodies = Nested::new(&own, &[]);
        let files: FxHashSet<_> = own.iter().map(|s| s.file).collect();
        for m in (cx.modules.iter()).filter(|m| files.contains(&m.ast.span.file)) {
            let beside = m.ast.items.iter().map(|i| i.span);
            (declared.0).extend(beside.filter(|i| bodies.innermost(i).is_some()));
        }
        Inside(Nested::new(&own, &declared.0))
    }

    /// Is the code at `s` of one of the bodies: is the innermost of all these places around it one of
    /// theirs?
    pub fn own(&self, s: &Span) -> bool {
        self.0.innermost(s).is_some_and(|p| p.own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::FileId;

    #[test]
    fn the_innermost_place_around_says_whose_it_is() {
        let at = |file, lo, hi| Span {
            file: FileId(file),
            lo,
            hi,
        };
        // A module's statements, with two functions beside them, of which one is a body too, and a
        // function declared in that one; and a body in another file.
        let own = [at(0, 0, 100), at(0, 30, 60), at(1, 5, 9)];
        let declared = [at(0, 10, 20), at(0, 30, 60), at(0, 40, 50)];
        let p = Inside(Nested::new(&own, &declared));
        let is = |s: Span| p.own(&s);
        assert!(is(at(0, 0, 100)) && is(at(0, 1, 2)) && is(at(0, 25, 28)) && is(at(0, 70, 71)));
        assert!(is(at(0, 30, 60)) && is(at(0, 31, 32)) && is(at(0, 55, 56)));
        assert!(!is(at(0, 10, 20)) && !is(at(0, 12, 13)));
        assert!(!is(at(0, 40, 50)) && !is(at(0, 41, 42)));
        assert!(is(at(1, 5, 9)) && !is(at(1, 4, 6)) && !is(at(1, 20, 21)));
        assert!(!is(at(0, 90, 101)) && !is(at(2, 1, 2)));
    }
}
