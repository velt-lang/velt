//! Which functions can throw, and which function types' values: one yes or no each, found once
//! from the checked bodies, before anything is lowered (#7066).
//!
//! The checker's types say what may be thrown at most. Where the answer here is "no", a function
//! returns its result plainly and a call of it has no test. The code of a function and its
//! callers must agree, so everything that asks what a function or a function type throws asks
//! here (`ask.rs`).
//!
//! - A function throws where its body has a `throw` or a call of one that throws, outside a `try`
//!   with a `catch` (`scan.rs`).
//! - The methods one table slot may hold have one answer.
//! - A function type has one answer: whether a function that throws is made a value of a type
//!   that may be it (`types.rs`). A closure's code is called through its type, so its answer is
//!   its type's. That holds because a function value never changes its type: a conversion makes
//!   a closure of the new one (`stored.rs` checks it).
//! - A generic function has the types of the functions it is given and calls, in its own type
//!   parameters (`map` its callback's): an instance throws where a value of one of them does. A
//!   closure made in a generic function likewise: what `compose(f, g)` gives throws where `f` or
//!   `g` does.
//! - A generator's errors come out of the steps of who reads it: a generator type is as a
//!   function type, its values the generators of the functions that give it.

mod array_views;
mod ask;
mod generated;
mod held;
#[cfg(test)]
mod missing;
mod promises;
mod questions;
mod read_generators;
mod record_views;
mod scan;
mod settlers;
mod shapes;
mod solve;
mod standing;
#[cfg(debug_assertions)]
mod stored;
mod stored_lists;
mod texts;
mod traps;
mod types;
mod which;

use std::cell::RefCell;
use std::collections::BTreeSet;

use super::{known_calls::KnownCalls, whole::Whole};
use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{DefId, Expr, Program, TyId, TyKind, TyTable};

use record_views::Asked;
use types::{alike, fill};

pub(super) use array_views::Viewed;
pub(super) use ask::{explains, strict};
#[cfg(test)]
pub(crate) use missing::{ignoring_errors_of, lost_misses};
pub(super) use scan::finally_may_throw;
pub(super) use shapes::AnsweredShapes;
pub(super) use standing::Standing;

/// How long a chain of functions given to functions is followed.
const CHAIN: u32 = 12;

/// What may throw in a body.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Source {
    /// It throws whatever its type arguments are.
    Always,
    /// A call of the function, with these type arguments.
    Fn(DefId, Vec<TyId>),
    /// An `await` of a call of this async function, whose body throws where it does.
    Body(DefId),
    /// An `await` of a promise of this value type, whoever made it.
    Promise(TyId),
    /// An operation on an `any` that may run an accessor or a trap of the program.
    Getter,
    /// The text of an object, which its `toString` may write.
    Text,
    /// A call through a slot of an interface, or of a class (of the class that has it first).
    Slot(DefId, u32),
    /// What gives the class's fields their first values, for these type arguments (`None`: the
    /// class's own parameters).
    Inits(DefId, Option<Vec<TyId>>),
    /// A call of a value of this function type, or a step of a generator of this type.
    Value(TyId),
    /// An operation on an array of this type, whose elements are of a type parameter: where such
    /// an array may be a view of a proxy, it may run a trap (`Scan::arrays`).
    /// Of a record of this type, a read, which may run an accessor.
    Viewed(TyId),
    /// Writing the text of a value of this type, a type parameter's in part (texts.rs).
    TextOf(TyId),
    /// A call of the closure by the name of a constant that holds it (known_calls.rs): what this one
    /// throws, not what a value of its type may.
    Known(DefId),
    /// A step of a generator that a call of this generator function has just made, for these type
    /// arguments, or its close.
    Steps(DefId, Vec<TyId>),
    /// A write into a record of this type, or a `delete` from it, whose values are of a type
    /// parameter: where such a record may be a view, its object may refuse it (record_views.rs).
    Refused(TyId),
}

/// What closures the callees of calls are known to hold (known_calls.rs).
#[derive(Clone, Copy)]
pub(super) struct Closures<'a> {
    pub known: &'a KnownCalls,
    pub hir: Whole<'a>,
}

impl Closures<'_> {
    /// The closure that the callee `f` is, whatever else its type may hold.
    fn callee(&self, f: &Expr) -> Option<DefId> {
        self.known.closure(self.hir, f)
    }
}

/// A function made a value, or the generator a generator function's call gives.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Made {
    ty: TyId,
    of: DefId,
    generator: bool,
    /// It throws whatever its type arguments are.
    throws: bool,
    /// The function types it throws by, in the type parameters `ty` is written with.
    by: Vec<TyId>,
}

/// The answers of a program.
#[derive(Default)]
pub(super) struct CanThrow {
    /// By definition: does it throw whatever its type arguments are?
    fns: Vec<bool>,
    /// Do instances of one shape share a body (shape/mod.rs), and so an answer?
    shapes: bool,
    /// The types of the functions a generic function is given and calls.
    by: FxHashMap<DefId, Vec<TyId>>,
    slots: FxHashSet<(DefId, u32)>,
    /// The functions whose address goes to code that calls them as ones that throw nothing (a
    /// future's poll, a callback of C): what one throws is uncaught.
    plain: FxHashSet<DefId>,
    /// May an accessor of an object the program has a view of throw?
    views: bool,
    /// May a trap of a proxy the program makes throw?
    traps: bool,
    /// Does a proxy run code of the program at all?
    trapped: bool,
    /// May a function throw that an `any` can hold, or a member of what one holds?
    held: bool,
    /// May what writes an object's text throw?
    texts: bool,
    /// The async functions whose body may throw: the promise of any other never rejects, whatever
    /// its type says. And the generator functions whose steps may.
    bodies: FxHashSet<DefId>,
    /// The closures, each with its function type in its own terms.
    closures: FxHashMap<DefId, TyId>,
    /// The closures that are only called, by the name of the constant that holds each: no values of a
    /// function type, their code gives its result as that of a function does.
    by_name: FxHashSet<DefId>,
    /// The functions that may throw and are made values.
    made: Vec<Made>,
    /// The function types whose values std's prebuilt objects (velt_common `std_hooks/prebuilt.rs`)
    /// take out of memory the program puts them in, or the other way round: with one error type for
    /// all, they throw, in the program and in the object, which know nothing of each other's
    /// functions.
    raw: Vec<TyId>,
    /// The value types of the promises that may reject, some in type parameters (promises.rs);
    /// `None`: any.
    promises: Option<Vec<TyId>>,
    /// What a proxy may stand in for, by which this was found.
    standing: Standing,
    /// May a field's read or write throw at all in this program? Else `standing` says nothing.
    runs_traps: bool,
    /// May an array that is a view throw (`Standing::arrays`)?
    arrays: bool,
    /// May a read of a record that is a view throw (`Standing::records`)?
    records: bool,
    /// The function types asked about so far, and the array and record types.
    values: RefCell<FxHashMap<TyId, bool>>,
}

impl CanThrow {
    /// Are the two one answer? Not looked at: `values`, the questions asked so far, and by what a
    /// proxy may stand in for they were found.
    pub(super) fn same(&self, other: &CanThrow) -> bool {
        let CanThrow {
            fns,
            shapes,
            by,
            slots,
            plain,
            views,
            traps,
            trapped,
            held,
            texts,
            bodies,
            closures,
            by_name,
            made: _,
            raw,
            promises,
            standing: _,
            runs_traps,
            arrays,
            records,
            values: _,
        } = self;
        let made = |m: &[Made]| m.iter().map(|m| format!("{m:?}")).collect::<BTreeSet<_>>();
        let types = |t: &[TyId]| t.iter().copied().collect::<FxHashSet<_>>();
        let of_values = |p: &Option<Vec<TyId>>| p.as_deref().map(types);
        (fns, shapes, by, slots, plain, bodies, closures)
            == (
                &other.fns,
                &other.shapes,
                &other.by,
                &other.slots,
                &other.plain,
                &other.bodies,
                &other.closures,
            )
            && (views, traps, trapped, held, texts, runs_traps)
                == (
                    &other.views,
                    &other.traps,
                    &other.trapped,
                    &other.held,
                    &other.texts,
                    &other.runs_traps,
                )
            && types(raw) == types(&other.raw)
            && *arrays == other.arrays
            && *by_name == other.by_name
            && (!arrays || self.standing.arrays == other.standing.arrays)
            && (*records, &self.standing.records) == (other.records, &other.standing.records)
            && of_values(promises) == of_values(&other.promises)
            && made(&self.made) == made(&other.made)
    }

    /// Of `p`, where the functions `missed` throw whatever is found in them, and a proxy may stand
    /// in for `standing`. `known`: the closure a callee is known to hold.
    pub(super) fn of(
        p: &Program,
        types: &mut TyTable,
        missed: &BTreeSet<DefId>,
        standing: Standing,
        shapes: bool,
        known: Option<Closures<'_>>,
    ) -> CanThrow {
        let mut solver = solve::Solver::new(p, types, &standing, known);
        solver.shapes = shapes;
        let mut c = solver.solve(missed);
        c.standing = standing;
        c.shapes = shapes;
        c
    }

    fn throws(&self, d: DefId) -> bool {
        self.fns.get(d.0 as usize).copied().unwrap_or(true)
    }

    /// May a value of type `t` be one that crosses between a program and an object ([`Self::raw`])?
    fn crosses(&self, p: &Program, types: &TyTable, t: TyId) -> bool {
        (self.raw.iter()).any(|&r| alike(p, types, r, t, &mut vec![]))
    }

    /// Does a value of function type `t` (of lowering's types) throw?
    fn value(&self, p: &Program, types: &mut TyTable, t: TyId) -> bool {
        let mut seen = FxHashSet::default();
        let yes = self.value_in(p, types, t, &mut seen, 0);
        let mut known = self.values.borrow_mut();
        if !yes {
            known.extend(seen.into_iter().map(|t| (t, false)));
        }
        known.insert(t, yes);
        yes
    }

    fn value_in(
        &self,
        p: &Program,
        types: &mut TyTable,
        t: TyId,
        seen: &mut FxHashSet<TyId>,
        chain: u32,
    ) -> bool {
        if let Some(&known) = self.values.borrow().get(&t) {
            return known;
        }
        match types.kind(t) {
            TyKind::Array(_) => return self.arrays && self.standing.arrays.may(p, types, t),
            // The text of an `x` (`Solver::values_of`).
            &TyKind::Ptr(x) => return self.text(p, types, x),
            _ => {}
        }
        let viewed = &self.standing.records;
        match record_views::asked(p, types, t) {
            Some(Asked::Read(v)) => return self.records && viewed.may_have(p, types, v),
            Some(Asked::Write(v)) => return viewed.may_have(p, types, v),
            None => {}
        }
        if let Some((d, targs)) = generated::instance(|d| p.def(d), types, t) {
            let of = generated::bodies(p, types, d, targs);
            return of.into_iter().any(|b| self.throws(b));
        }
        let given = p.generator_throw && matches!(types.kind(t), TyKind::Adt(..));
        if chain > CHAIN || given {
            return true;
        }
        if !seen.insert(t) {
            return false;
        }
        if self.crosses(p, types, t) {
            return true;
        }
        self.made.iter().any(|m| {
            let mut binds = vec![];
            if !alike(p, types, m.ty, t, &mut binds) {
                return false;
            }
            m.throws
                || m.by.iter().any(|&by| {
                    let by = fill(types, by, &binds);
                    may_throw(types, by) && self.value_in(p, types, by, seen, chain + 1)
                })
        })
    }

    /// Is `t`, an array or record type lowering has views of, none by the set this was found by, where a
    /// view may throw?
    fn lost_view(&self, p: &Program, types: &TyTable, t: TyId) -> bool {
        if let Some(v) = record_views::record_value(|d| p.def(d), types, t) {
            return !self.standing.records.may_have(p, types, v);
        }
        self.arrays && !self.standing.arrays.may(p, types, t)
    }

    /// The functions made values of a type that may be `t`, for `VELT_CAN_THROW=why`.
    fn explain(&self, p: &Program, types: &mut TyTable, t: TyId) -> String {
        let mut out = String::new();
        for m in &self.made {
            let mut binds = vec![];
            if alike(p, types, m.ty, t, &mut binds) {
                if let velt_sema::hir::Def::Fn(f) = p.def(m.of) {
                    let by: Vec<TyId> = m.by.iter().map(|&b| fill(types, b, &binds)).collect();
                    out += &format!("{} {} by {by:?}; ", f.name, m.throws);
                }
            }
        }
        out
    }

    /// Is `d` a closure the program makes?
    pub(super) fn knows_closure(&self, d: DefId) -> bool {
        self.closures.contains_key(&d)
    }

    /// What `new` answers otherwise than this of a function this knows, by name, if anything.
    /// `p` is the program of `new`. A closure is known to the function that makes it alone, which is
    /// lowered again where it makes others now.
    pub(super) fn other_answers(&self, new: &CanThrow, p: &Program) -> Option<&'static str> {
        let own = |d: &DefId| {
            let made = |f: &velt_sema::hir::FnDef| f.name.contains("::{closure#");
            matches!(p.def(*d), velt_sema::hir::Def::Fn(f) if made(f))
        };
        let same_closures = (self.closures.iter())
            .all(|(d, t)| new.closures.get(d).map_or(own(d), |now| now == t))
            && (new.closures.keys())
                .all(|d| self.closures.contains_key(d) || d.0 as usize >= self.fns.len() || own(d));
        let same = [
            (
                "functions",
                new.fns.get(..self.fns.len()) == Some(&self.fns[..]),
            ),
            ("calls of what is given", self.by == new.by),
            ("slots", self.slots == new.slots),
            ("plain functions", self.plain == new.plain),
            ("accessors", self.views == new.views),
            ("traps", self.traps == new.traps),
            (
                "arrays that may be views",
                (self.arrays, &self.standing.arrays) == (new.arrays, &new.standing.arrays),
            ),
            (
                "records that may be views",
                (self.records, &self.standing.records) == (new.records, &new.standing.records),
            ),
            ("a proxy's code", self.trapped == new.trapped),
            ("members of an `any`", self.held == new.held),
            ("texts", self.texts == new.texts),
            ("async functions", self.bodies == new.bodies),
            ("closures", same_closures && self.by_name == new.by_name),
            ("function values", self.made == new.made),
            ("values of the hooks", self.raw == new.raw),
            ("promises", self.promises == new.promises),
        ];
        same.into_iter().find(|(_, same)| !same).map(|(of, _)| of)
    }
}

impl std::fmt::Display for CanThrow {
    /// The counts, for `VELT_LOWER_PROFILE`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let known = self.values.borrow();
        write!(
            f,
            "{} of {} functions, {} slots, {} of {} function types called, {} made values",
            self.fns.iter().filter(|y| **y).count(),
            self.fns.len(),
            self.slots.len(),
            known.values().filter(|y| **y).count(),
            known.len(),
            self.made.len(),
        )
    }
}

/// Is `d` the prelude's class of sync generators, or of async ones?
fn is_generator(p: &Program, d: DefId) -> bool {
    [false, true].iter().any(|&of| generators(p, d, of))
}

/// Is `d` the prelude's class of async generators, or with `is_async` false of sync ones?
fn generators(p: &Program, d: DefId, is_async: bool) -> bool {
    let name = match is_async {
        true => velt_common::std_item!(prelude_async_generator, "AsyncGenerator"),
        false => velt_common::std_item!(prelude_iter, "Generator"),
    };
    matches!(p.def(d), velt_sema::hir::Def::Adt(a) if a.name == name)
}

/// Does the function type or generator type `t` say that its values may throw?
fn may_throw(types: &TyTable, t: TyId) -> bool {
    match types.kind(t) {
        TyKind::Adt(_, args) if args.len() > 1 => !matches!(types.kind(args[1]), TyKind::Never),
        TyKind::FnPtr { throws, .. } => !matches!(types.kind(*throws), TyKind::Never),
        _ => true,
    }
}
