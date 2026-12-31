//! Which values lowering follows the owner of (docs/internals/design/semantics.md "Which types are
//! counted"): a value kept somewhere is taken over from what is done with it, or shared, and a
//! share gets the object type in it counted.

use velt_sema::hir::{self, AdtKind, TyId, TyKind, UseMode};

use super::{Cx, FnLower};

impl Cx<'_> {
    /// Does a value of this type have an owner to follow: one it is moved or shared from? Every
    /// value that needs dropping has, and so has one with an object in it that the program changes
    /// (`Program::assigned_objects`), though an object of numbers owns nothing: a second name for
    /// it is the same object, and only a share, which every place that keeps a value makes of what
    /// is neither moved to it nor made for it, gets its type counted (boxing/). Whatever hands
    /// values on asks this; code that releases one asks [`Self::needs_drop`], so an object nobody
    /// shares costs nothing.
    pub(super) fn tracked(&mut self, t: TyId) -> bool {
        super::record::answer("tracked", t, |_| self.find_tracked(t))
    }

    fn find_tracked(&mut self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        if let Some(&b) = self.lay.tracked_memo.get(&t) {
            return b;
        }
        // Provisional answer for recursive types, as in `needs_drop`.
        self.lay.tracked_memo.insert(t, false);
        let b = self.needs_drop(t)
            || match self.kind(t) {
                TyKind::Adt(d, _) if self.changed_object(d) => true,
                TyKind::Adt(..) | TyKind::Tuple(_) | TyKind::Result(..) => {
                    self.part_types(t).into_iter().any(|p| self.tracked(p))
                }
                TyKind::Option(e, _) => self.tracked(e),
                _ => false,
            };
        self.lay.tracked_memo.insert(t, b);
        b
    }

    /// Is `d` an object type, a reference as every object is, whose objects the program changes?
    fn changed_object(&self, d: hir::DefId) -> bool {
        match self.hir.def(d) {
            hir::Def::Adt(a) => {
                a.kind != AdtKind::Class
                    && !a.is_copy
                    && self.marked(crate::lower::std_defs::not_there::Mark::Assigned, d)
            }
            _ => false,
        }
    }
}

impl FnLower<'_, '_> {
    /// [`Cx::tracked`] of a type of this function's.
    pub(super) fn tracked(&mut self, t: TyId) -> bool {
        let t = self.sub(t);
        self.cx.tracked(t)
    }

    /// Is `e` read out of a place that keeps its value, so that consuming it copies the value
    /// (a tuple in it becomes a second tuple: boxing/tuples.rs)? A variable it moves out of
    /// gives its value away. Every form of expression has its answer here: a new one that hands
    /// on a value some place keeps would be a second name nobody counts.
    pub(super) fn copies_place(&self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(id, UseMode::Move) => !self.info[id.0 as usize].droppable,
            // The same value as another type.
            K::Cast(x) | K::Upcast(x) | K::Downcast(x) => self.copies_place(x),
            K::Local(..)
            | K::Global(_)
            | K::Field { .. }
            | K::Index { .. }
            | K::UnwrapSome(..)
            | K::UnwrapVariant { .. } => true,
            // Made here, of operands that are consumed themselves.
            K::Lit(_)
            | K::Unary { .. }
            | K::Binary { .. }
            | K::Logical { .. }
            | K::FnRef(..)
            | K::Closure(_)
            | K::AdtLit { .. }
            | K::Variant { .. }
            | K::ArrayLit(_)
            | K::ConstArray(_)
            | K::Tuple(_)
            | K::WrapSome(_)
            | K::New { .. }
            | K::ToDyn { .. } => false,
            // The value of the branch taken, consumed there.
            K::If { .. } | K::Block(_) | K::Match { .. } => false,
            // What a function returns is the caller's, and so is an awaited promise's value: one
            // awaited again is shared, with the value in it (glue/clone.rs `share_promise`).
            K::Call { .. } | K::Await(_) => false,
            // No value.
            K::Assign { .. } | K::CompoundAssign { .. } | K::Throw(_) => false,
        }
    }
}
