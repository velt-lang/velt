//! The `any`s that remember a type: that of `x || a` (`body::any_fallback`), and the one a call of an
//! overloaded function gives, which remembers the first signature's result
//! (`body::expr::overload_any`).

use super::Types;
use crate::hir::TyId;

impl Types {
    /// The `any` that remembers `fallback` ([`Self::any_twins`]).
    pub fn any_or(&mut self, any: TyId, fallback: TyId) -> TyId {
        if let Some(&t) = self.any_twins.get(&fallback) {
            return t;
        }
        let k = self.kind(any).clone();
        let t = self.table.twin(k);
        self.any_twins.insert(fallback, t);
        self.any_fallbacks.insert(t, (any, fallback));
        t
    }

    /// [`Self::any_or`] of a call of an overloaded function: a twin of its own.
    pub fn overload_any(&mut self, any: TyId, first: TyId) -> TyId {
        if let Some(&t) = self.overload_anys.get(&first) {
            return t;
        }
        let k = self.kind(any).clone();
        let t = self.table.twin(k);
        self.overload_anys.insert(first, t);
        self.any_fallbacks.insert(t, (any, first));
        t
    }

    /// The first signature's result that `t`, an [`Self::overload_any`], remembers.
    pub fn overload_first(&self, t: TyId) -> Option<TyId> {
        let &(_, first) = self.any_fallbacks.get(&t)?;
        (self.overload_anys.get(&first) == Some(&t)).then_some(first)
    }
}
