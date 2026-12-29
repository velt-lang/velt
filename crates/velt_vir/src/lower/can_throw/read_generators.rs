//! What reads a generator throws what its steps do.

use velt_sema::hir::{Expr, ExprKind as E, TyKind};

use super::scan::Scan;
use super::Source;

impl Scan<'_, '_> {
    /// What steps the generator `g` throws its errors: those of the one a `let` of this body has just
    /// made, or of any of its type.
    pub(super) fn generator(&mut self, g: &Expr) {
        let TyKind::Adt(d, args) = self.p.types.kind(g.ty) else {
            return;
        };
        let says = args.get(1).is_some_and(|&e| !self.never(e));
        if !says || !super::is_generator(self.p, *d) {
            return;
        }
        // Without one error type for all an async one's type says it.
        if super::generators(self.p, *d, true) && self.p.types.one_error.is_none() {
            return self.source(Source::Always);
        }
        let made = match g.kind {
            E::Local(l, _) => self.made_here.get(&l).cloned(),
            _ => None,
        };
        self.source(match made {
            Some((d, targs)) => Source::Steps(d, targs),
            None => Source::Value(g.ty),
        });
    }
}
