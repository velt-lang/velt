//! Which operations on an array may throw because it may be a view of an `any`'s
//! (std/lang/hooks/array_view.velt).

use std::collections::BTreeSet;

use velt_sema::hir::{self, AdtKind, Def, DefId, Mentions, Program, TyId, TyKind, TyTable};

use super::solve::{is_std, Solver};
use super::standing::shape;
use super::types::open;
use super::Source;
use crate::lower::Cx;

/// The array types a value of which may be a view, by their elements, or the record types, by their
/// values, as [`named`] names them. Lowering has the same types under other numbers, so they go by name:
/// two types of one name count for each other. The tuples have one name for all.
/// Lowering tests the values of these types alone (`Boxing::array_views`), and what throws goes by the
/// same: a program with views of `number[]` and none of a `f32[]` pays nothing for one, nor for the
/// arrays of its classes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::lower) struct Viewed(BTreeSet<Option<String>>);

impl Viewed {
    /// Notes the array type `t` of `types`.
    pub(in crate::lower) fn note(&mut self, p: Defs<'_>, types: &TyTable, t: TyId) {
        if let TyKind::Array(e) = types.kind(t) {
            self.note_of(p, types, *e);
        }
    }

    /// Notes that a tuple may be a view: of any type, as they are few.
    pub(in crate::lower) fn note_tuple(&mut self) {
        self.0.insert(Some(TUPLE.into()));
    }

    /// Notes the type of the elements, or a record's values, `e`.
    pub(in crate::lower) fn note_of(&mut self, p: Defs<'_>, types: &TyTable, e: TyId) {
        self.0.insert(named(p, types, e, 0));
    }

    /// Notes a type of which nothing is known but that it is one of these, and none of a number, `bool`
    /// or `string`.
    pub(in crate::lower) fn note_other(&mut self) {
        self.0.insert(Some(OTHER.into()));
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
        (types.may_mention(e, Mentions::PARAM) || open_within(p, types, e, 0)) && any()
            || self.0.contains(&named(&|d| p.def(d), types, e, 0))
            || self.0.contains(&Some(OTHER.into())) && !is_scalar(types, e)
    }

    /// Is no value of any of these types a view?
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// How [`Viewed`] names the tuples.
const TUPLE: &str = "tuple";

/// How [`Viewed`] names a type it was told no more of.
const OTHER: &str = "another";

/// The definitions of the program, by number.
type Defs<'a> = &'a dyn Fn(DefId) -> &'a Def;

/// Is `e` a number, `bool` or `string`?
pub(in crate::lower) fn is_scalar(types: &TyTable, e: TyId) -> bool {
    matches!(
        types.kind(e),
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
    )
}

/// The name of `e` in [`Viewed`], `None` for all types without one together. An object type goes by the
/// names of its fields and a union by its being one, whichever definition says it. What a type may be
/// nothing of, and that it is counted, is no part of the name.
fn named(p: Defs<'_>, types: &TyTable, e: TyId, depth: u32) -> Option<String> {
    let of = |x: TyId| named(p, types, x, depth + 1);
    if depth > DEPTH {
        return None;
    }
    let (d, args) = match types.kind(e) {
        k if is_scalar(types, e) => return Some(format!("{k:?}")),
        TyKind::Array(x) => return Some(of(*x)? + "[]"),
        TyKind::Option(x, _) => return Some(of(*x)? + "?"),
        TyKind::Shared(x) => return named(p, types, *x, depth),
        TyKind::Adt(d, args) | TyKind::Dyn(d, args) => (*d, args),
        _ => return None,
    };
    let mut name = match p(d) {
        Def::Adt(a) if a.kind == AdtKind::Anon => return Some(shape(a).join(",")),
        Def::Enum(e) if e.is_union => return Some("union".into()),
        _ => format!("{d:?}"),
    };
    for &x in args {
        name += "<";
        name += &of(x)?;
    }
    Some(name)
}

/// Is `e`, or a part of it, a type that may be another once its parameters are known ([`open`])? A union
/// of one that is left with one member has that member's name in lowering.
fn open_within(p: &Program, types: &TyTable, e: TyId, depth: u32) -> bool {
    let k = types.kind(e);
    let within = |x: &TyId| open_within(p, types, *x, depth + 1);
    open(p, types, k)
        || depth <= DEPTH
            && match k {
                TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => within(x),
                TyKind::Adt(_, args) | TyKind::Dyn(_, args) => args.iter().any(within),
                _ => false,
            }
}

/// Before the names of what a view does with its original.
const ORIGINAL: &str = concat!(
    velt_common::std_module!(lang_hooks_array_view_original),
    "::"
);

/// How deep a type is named.
const DEPTH: u32 = 4;

impl Solver<'_, '_> {
    /// May an operation on an array that is a view fail? The view's original may hold an element that
    /// isn't of the view's type, which a read converts; it may be frozen, which refuses a write; and it
    /// may be a proxy or hold objects with accessors, whose code throws. Each is an error of the
    /// operation, which goes on to whoever called the function that does it. An array that is no view has
    /// none of them, so only operations on arrays of the types of [`Viewed`] ask.
    ///
    /// Not without one error type for all: the checker's types say there what may be thrown.
    pub(super) fn view_faults(&self) -> bool {
        self.p.types.one_error.is_some()
    }

    /// What the stable sort of an array that is a view may throw besides (array_view_ops.rs
    /// `view_sort_branch`), for the sort's own type parameter: where no array of the type is a view it
    /// has no such branch.
    pub(super) fn view_sort(&mut self) -> Source {
        let own = self.types.intern(TyKind::Param(0));
        Source::Viewed(self.types.intern(TyKind::Array(own)))
    }

    /// The `T[]` whose view one of std's functions of an `ArrayView<T>` is given. What the function does
    /// with the original may fail where an array of that type may be a view, as each operation on such an
    /// array says that calls it: caller and callee have one answer.
    pub(super) fn viewed_by(&mut self, f: &hir::FnDef) -> Option<TyId> {
        let p = self.p;
        let x = element(&p.types, |d| p.def(d), f)?;
        Some(self.types.intern(TyKind::Array(x)))
    }

    /// Is `s`, in one of those functions, what an operation on the view's original may run? They are
    /// functions of their own too, for every view (std/lang/hooks/array_view_original.velt).
    pub(super) fn of_original(&self, s: &Source) -> bool {
        match s {
            Source::Getter => true,
            Source::Fn(d, _) => {
                matches!(self.p.def(*d), Def::Fn(f) if f.name.starts_with(ORIGINAL))
            }
            _ => false,
        }
    }

    /// Is `f` one of those of its own, in a program that has views?
    pub(super) fn writes_original(&self, f: &hir::FnDef) -> bool {
        self.view_faults() && !self.viewed.is_empty() && f.name.starts_with(ORIGINAL)
    }
}

impl Cx<'_> {
    /// Is `d` a function of an array's view? At a type whose arrays are no views it throws nothing, and
    /// what its body could throw there never runs: not found to be missed (`Cx::miss`).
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

impl Solver<'_, '_> {
    /// In `velt dev`: may the program's function `f` throw after a small edit, though nothing in it does
    /// now? One that has an array that may be a view at hand, whose first `push` or read would make it
    /// one that throws: its callers would change with it, and one that runs already is a restart. So it is
    /// one from the start.
    pub(super) fn may_come_to_throw(&self, f: &hir::FnDef) -> bool {
        self.dev && self.view_faults() && !self.viewed.is_empty() && !is_std(&f.name) && {
            let at_hand = f.body.locals.iter().map(|l| l.ty).chain([f.ret]);
            at_hand.into_iter().any(|t| self.holds_viewed(t, DEPTH))
        }
    }

    /// Is a value of the type `t` an array that may be a view, or has it one within?
    fn holds_viewed(&self, t: TyId, depth: u32) -> bool {
        if depth == 0 {
            return false;
        }
        let types = &self.p.types;
        let within = |x: TyId| self.holds_viewed(x, depth - 1);
        match types.kind(t) {
            TyKind::Array(x) => self.viewed.may(self.p, types, t) || within(*x),
            TyKind::Option(x, _) | TyKind::Promise(x, _) | TyKind::Shared(x) => within(*x),
            TyKind::Tuple(xs) => xs.iter().any(|x| within(*x)),
            TyKind::Adt(d, args) => {
                args.iter().any(|x| within(*x))
                    || matches!(self.p.def(*d), Def::Adt(a) if !is_std(&a.name)
                        && a.fields.iter().any(|x| within(x.ty)))
            }
            _ => false,
        }
    }
}
