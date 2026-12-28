//! std's functions of a view of an array (std/lang/hooks/array_view.velt), which run a proxy's traps
//! where the view's original is one.

use std::collections::BTreeSet;

use velt_sema::hir::{self, Def, DefId, Mentions, Program, TyId, TyKind, TyTable};

use super::solve::{is_std, Solver};
use super::types::open;
use super::Source;
use crate::lower::Cx;

/// The array types a value of which may be a view, by their elements, or the record types, by their
/// values: a number type, `bool` or `string` by its name, `None` for all others together, and the
/// tuples, whose types lowering may have under other numbers.
/// Lowering tests the values of these types alone (`Boxing::array_views`), and what throws goes by the
/// same: a program with a `Proxy` whose trap throws and no view of a `f32[]` pays nothing for one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::lower) struct Viewed(BTreeSet<Option<String>>);

impl Viewed {
    /// Notes the array type `t` of `types`.
    pub(in crate::lower) fn note(&mut self, types: &TyTable, t: TyId) {
        if let TyKind::Array(e) = types.kind(t) {
            self.note_of(types, *e);
        }
    }

    /// Notes that a tuple may be a view: of any type, as they are few.
    pub(in crate::lower) fn note_tuple(&mut self) {
        self.0.insert(Some(TUPLE.into()));
    }

    /// Notes the type of the elements, or a record's values, `e`.
    pub(in crate::lower) fn note_of(&mut self, types: &TyTable, e: TyId) {
        self.0.insert(scalar(types, e));
    }

    /// Notes a type that is known by nothing but its being one of these.
    pub(in crate::lower) fn note_other(&mut self) {
        self.0.insert(None);
    }

    /// May a value of the array type `t` be a view? One of elements that aren't known whole, a type
    /// parameter's or anything's (`types::fill`), may where any array may.
    pub(super) fn may(&self, p: &Program, types: &TyTable, t: TyId) -> bool {
        match types.kind(t) {
            TyKind::Array(e) => self.may_have(p, types, *e),
            TyKind::Tuple(_) => self.0.contains(&Some(TUPLE.into())),
            _ => !self.is_empty(),
        }
    }

    /// May one of elements, or of values, `e` be a view?
    pub(super) fn may_have(&self, p: &Program, types: &TyTable, e: TyId) -> bool {
        let any = || self.0.iter().any(|n| n.as_deref() != Some(TUPLE));
        (types.may_mention(e, Mentions::PARAM) || open(p, types, types.kind(e))) && any()
            || self.0.contains(&scalar(types, e))
    }

    /// Is no value of any of these types a view?
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How [`Viewed`] names the tuples.
const TUPLE: &str = "tuple";

fn scalar(types: &TyTable, e: TyId) -> Option<String> {
    match types.kind(e) {
        k @ (TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str) => {
            Some(format!("{k:?}"))
        }
        _ => None,
    }
}

impl Solver<'_, '_> {
    /// What the stable sort of an array that is a view may throw besides (array_view_ops.rs
    /// `view_sort_branch`), for the sort's own type parameter: where no array of the type is a view it
    /// has no such branch.
    pub(super) fn view_sort(&mut self) -> Source {
        let own = self.types.intern(TyKind::Param(0));
        Source::Viewed(self.types.intern(TyKind::Array(own)))
    }

    /// The `T[]` whose view one of std's functions of an `ArrayView<T>` is given. What the function does
    /// with the original may run a trap where an array of that type may be a view of a proxy, as each
    /// operation on such an array says that calls it: caller and callee have one answer.
    pub(super) fn viewed_by(&mut self, f: &hir::FnDef) -> Option<TyId> {
        let p = self.p;
        let x = element(&p.types, |d| p.def(d), f)?;
        Some(self.types.intern(TyKind::Array(x)))
    }

    /// Is `s`, in one of those functions, what an operation on the view's original may run? They are
    /// functions of their own too, for every view (std/lang/hooks/array_view_original.velt).
    pub(super) fn of_original(&self, s: &Source) -> bool {
        const OF: &str = velt_common::std_item!(lang_hooks_array_view_original, "");
        match s {
            Source::Getter => true,
            Source::Fn(d, _) => matches!(self.p.def(*d), Def::Fn(f) if f.name.starts_with(OF)),
            _ => false,
        }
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
