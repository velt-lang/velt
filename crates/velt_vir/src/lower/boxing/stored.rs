//! How a value of a type is stored by the counted types: in place, or as a counted box.

use velt_sema::hir::{TyId, TyKind};

use super::Boxing;
use crate::lower::Cx;

impl Cx<'_> {
    /// `counted` against a candidate set.
    pub(in crate::lower) fn counted_in(&self, b: &Boxing, t: TyId) -> bool {
        let t = self.ph_rep(t);
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => b.roots.contains(&self.class_root(*d)),
            TyKind::Adt(d, _) if b.recursive.contains(d) => true,
            _ => b.boxes.contains(&t),
        }
    }

    /// Is `t` an array or object type stored as a counted box (a `Ptr` to its inline value)?
    pub(in crate::lower) fn boxed(&self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.boxing.recursive.contains(d) => true,
            _ => self.boxing.boxes.contains(&t),
        }
    }

    /// The inline layout of a boxed type's value (what the box holds).
    pub(in crate::lower) fn payload_ty(&mut self, t: TyId) -> crate::vir::Ty {
        match self.kind(t) {
            TyKind::Array(_) => crate::vir::Ty::Agg(self.array_agg()),
            _ => crate::vir::Ty::Agg(self.value_agg(t)),
        }
    }
}
