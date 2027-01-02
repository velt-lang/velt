//! std's functions of a view of an array (std/lang/hooks/array_view.velt), which run a proxy's traps
//! where the view's original is one.

use std::collections::BTreeSet;

use velt_sema::hir::{self, AdtKind, Def, DefId, Mentions, Program, TyId, TyKind, TyTable};

use super::solve::{is_std, Solver};
use super::standing::shape;
use super::traps::Makes;
use super::types::open;
use super::Source;
use crate::lower::Cx;

/// The array types a value of which may be a view, by their elements, or the record types, by their
/// values, as [`named`] names them. Lowering has the same types under other numbers, so they go by name:
/// two types of one name count for each other. The tuples have one name for all.
/// Lowering tests the values of these types alone (`Boxing::array_views`), and what throws goes by the
/// same: a program with a `Proxy` whose trap throws and no view of a `f32[]` pays nothing for one, nor for
/// the arrays of its classes where one of them may be a view.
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

/// How deep a type is named.
const DEPTH: u32 = 4;

/// Which views of arrays may run a trap that throws.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ArrayTraps {
    /// Any, and those of elements that may be an object.
    pub any: bool,
    pub of_objects: bool,
}

impl ArrayTraps {
    pub const ALL: ArrayTraps = ArrayTraps {
        any: true,
        of_objects: true,
    };

    /// `shapes`: one body of std's functions of a view is every element type's.
    pub fn new(traps: bool, shapes: bool, makes: Makes) -> ArrayTraps {
        let of_objects = traps && makes.any;
        ArrayTraps {
            any: traps && makes.of_array || shapes && of_objects,
            of_objects,
        }
    }

    pub fn some(self) -> bool {
        self.any || self.of_objects
    }

    /// Of those of the array type `t`?
    pub fn of(self, types: &TyTable, t: TyId) -> bool {
        self.any || self.of_objects && !holds_no_object(types, t)
    }
}

/// Is `t` a number, `bool` or `string`, or arrays of them, or one or nothing?
fn holds_no_object(types: &TyTable, t: TyId) -> bool {
    match types.kind(t) {
        TyKind::Array(x) | TyKind::Option(x, _) => holds_no_object(types, *x),
        _ => is_scalar(types, t),
    }
}

impl Solver<'_, '_> {
    /// May an operation on an array of the type `t` that is a view run code that throws: a trap of a proxy
    /// the program makes? The array is one behind a proxy of an array: an object that is none, or a proxy
    /// of one, is refused where it is cast. But an element that is an object may be any proxy, which is
    /// read where it is made one of the view's type. std makes proxies itself, its views of objects.
    ///
    /// Or one whose element isn't of the view's type, or whose frozen original refuses a write
    /// ([`Self::view_errors`]). (Known once every body is read.)
    pub(super) fn array_view_throws(&self, t: TyId) -> bool {
        let runs = ArrayTraps::new(self.traps, self.shapes, self.makes);
        self.view_errors() || runs.of(self.types, t)
    }

    /// Has the program views of objects, arrays or records? A read of one converts what the object holds
    /// by then, which may be of another type (`o.n = "x"` through an `any`), and that `TypeError` goes to
    /// a `catch` in whoever called, as the one of the cast does (#8084).
    pub(super) fn view_errors(&self) -> bool {
        self.p.types.one_error.is_some()
            && !(self.p.object_views.pairs.is_empty()
                && self.viewed.is_empty()
                && self.records.is_empty())
    }

    /// Is what is at `span` code that `velt dev` takes edits of, in a program with views? Whether such a
    /// function throws goes by each value it reads or writes, as that may be a view, so nearly any edit
    /// could change it, and the code of all who call it with it: a running one can't be swapped. Each counts as
    /// one that throws, then no edit changes that.
    pub(super) fn is_edited(&self, span: velt_common::Span) -> bool {
        self.view_errors() && self.edited.get(span.file.0 as usize) == Some(&true)
    }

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
        match s {
            Source::Getter | Source::View => true,
            Source::Fn(d, _) => matches!(self.p.def(*d), Def::Fn(f) if of_originals(&f.name)),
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

/// Is the function `name` one of std's that write what a view holds to its original?
pub(super) fn of_originals(name: &str) -> bool {
    name.starts_with(concat!(
        velt_common::std_module!(lang_hooks_array_view_original),
        "::"
    ))
}
