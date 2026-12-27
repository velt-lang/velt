//! std's functions of a view of an array (std/lang/hooks/array_view.velt), which run a proxy's traps
//! where the view's original is one.

use velt_sema::hir::{self, Def, DefId, TyId, TyKind, TyTable};

use super::solve::{is_std, Solver};
use super::Source;
use crate::lower::Cx;

impl Solver<'_, '_> {
    /// What the stable sort of an array that is a view calls instead, for the sort's own type
    /// parameters (array_view_ops.rs `view_sort_branch`): it may throw where the sort doesn't.
    pub(super) fn view_sort(&mut self) -> Option<Source> {
        let hook = velt_common::std_hook!(array_view_sort);
        let sort = (self.p.defs.iter()).position(|d| matches!(d, Def::Fn(f) if f.name == hook))?;
        let own = [0, 1].map(|i| self.types.intern(TyKind::Param(i)));
        Some(Source::Fn(DefId(sort as u32), own.to_vec()))
    }

    /// The `T[]` whose view one of std's functions of an `ArrayView<T>` is given. What the function does
    /// with the original may run a trap where an array of that type may be a view of a proxy, as each
    /// operation on such an array says that calls it: caller and callee have one answer.
    pub(super) fn viewed_by(&mut self, f: &hir::FnDef) -> Option<TyId> {
        let p = self.p;
        let x = element(&p.types, |d| p.def(d), f)?;
        Some(self.types.intern(TyKind::Array(x)))
    }
}

impl Cx<'_> {
    /// Is `d` a function of an array's view? At a type whose arrays are no views of a proxy it throws
    /// nothing, and what its body could throw there never runs: not found to be missed (`Cx::miss`).
    pub(in crate::lower) fn is_view_fn(&self, d: DefId) -> bool {
        let def = |d| self.hir.def(d);
        matches!(def(d), Def::Fn(f) if element(self.hir.types(), def, f).is_some())
    }
}

/// The `T` of the `ArrayView<T>` that the function `f` of std is given first.
fn element<'h>(types: &TyTable, def: impl Fn(DefId) -> &'h Def, f: &hir::FnDef) -> Option<TyId> {
    let TyKind::Adt(d, args) = types.kind(f.params.first()?.ty) else {
        return None;
    };
    let view = velt_common::std_hook!(array_view);
    let of = is_std(&f.name) && matches!(def(*d), Def::Adt(a) if a.name == view);
    args.first().copied().filter(|_| of)
}
