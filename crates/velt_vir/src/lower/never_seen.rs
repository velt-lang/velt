//! An object whose functions take a type argument seen as one whose functions take `never` there
//! (velt_sema `iface_adapt_never.rs`: `Arms<string, R>` as an `Arms<never, R>`), an `Upcast`: the
//! same object, as no function can be called through the target.

use velt_sema::hir::{TyId, TyKind};

use super::FnLower;

impl FnLower<'_, '_> {
    /// Is the `Upcast` of a `from` to a `to` one of these?
    fn seen_at_never(&self, from: TyId, to: TyId) -> bool {
        let (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) = (self.cx.kind(from), self.cx.kind(to))
        else {
            return false;
        };
        a == b
            && xs != ys
            && (xs.iter().zip(&ys)).all(|(x, y)| x == y || self.cx.is_never(*y))
            && !self.cx.is_class(from)
    }

    /// Is the `Upcast` of a `from` to a `to` one of these that is built as a new value from the
    /// same fields? As with a function with properties ([`FnLower::callable_copy`]), the two types
    /// are counted boxes of one layout once the program has been lowered with it, and then the
    /// value is the same box.
    pub(super) fn never_copy(&mut self, from: TyId, to: TyId) -> bool {
        if !self.seen_at_never(from, to) {
            return false;
        }
        for t in [from, to] {
            self.cx.note_share(t);
            self.cx.note_identity(t);
        }
        if !(self.cx.boxed(from) && self.cx.boxed(to)) {
            return true;
        }
        // The keys it keeps beyond its type's have a place of their own in one of them only.
        self.cx.extras_slot(from) != self.cx.extras_slot(to)
    }
}
