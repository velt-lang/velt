//! List literals that go somewhere as they are: new lists, which are no views.

use velt_sema::hir::{Expr, ExprKind as E, LocalId};

use super::scan::Scan;

/// An expression by its place in the program, which doesn't change while it is read.
pub(super) fn place(e: &Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

impl Scan<'_, '_> {
    /// The value `e` goes into a variable, a field, an element, an argument or a result: a list literal
    /// there is no view, and nothing is done with it but that. (What is done with one straight away
    /// tests for a view as with any. What gives one of two is asked of the two.)
    pub(super) fn stored(&mut self, e: &Expr) {
        match &e.kind {
            E::ArrayLit(_) | E::ConstArray(_) | E::Tuple(_) => _ = self.fresh.insert(place(e)),
            E::WrapSome(x) => self.stored(x),
            E::Block(b) => {
                self.fresh.insert(place(e));
                b.value.iter().for_each(|x| self.stored(x));
            }
            E::If { then, els, .. } => {
                self.fresh.insert(place(e));
                self.stored(then);
                self.stored(els);
            }
            _ => {}
        }
    }

    /// `value` goes to `to`.
    pub(super) fn assigned(&mut self, to: &Expr, value: &Expr) {
        self.stored(value);
        // (A constructor gives a new object's field its first value.)
        let new = |x: &Expr| self.ctor && matches!(x.kind, E::Local(LocalId(0), _));
        if matches!(&to.kind, E::Field { base, .. } if new(base)) {
            self.fresh.insert(place(to));
        }
    }
}
