//! The object literals that spread a class instance whose type hides some of its keys
//! (`body/expr/spread_class.rs`, #6860), and those a program shows: it prints, serializes, lists the
//! keys of, converts to an `any` or tests for a key a value that may hold one, or an object that took
//! its keys from one. The types of these keep the keys (`crate::extra_keys`), and the classes get the
//! method that reads them. Found once the bodies are checked, before code is generated from the types
//! ([`find`]), so the check needs no other round for it.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::{hook_index, HOOKS};
use velt_common::FileId;

use super::held_by::{Alike, HeldBy};
use super::holders::Holders;
use super::{related, Seen};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, TyId, TyKind};
use crate::visit_ref;

/// An object literal, or an object made of another one, that takes the keys its type `to` lacks.
#[derive(Clone)]
pub(crate) struct Into {
    /// The type of an object it takes them from, or the class of an instance.
    from: DefId,
    to: TyId,
    /// `from` is a class whose type hides them.
    whole: bool,
    /// One of them may be the value of a field `to` has.
    over: bool,
}

/// The copies of class instances that the program shows (module docs).
#[derive(Clone, Default)]
pub(crate) struct Whole {
    /// Every such literal, and what takes the keys an object of it keeps.
    pub(crate) into: Vec<Into>,
    /// Those of generic code (`{ ...t }` and a `...rest` of a type parameter's value), one for each
    /// instantiation (`Ctx::note_generic_spread`).
    pub(crate) generic: Vec<Into>,
    /// Their types.
    pub(crate) to: Vec<TyId>,
    /// `hir::Program::whole_copies`.
    pub(crate) methods: FxHashMap<DefId, (DefId, bool, Vec<String>)>,
    /// The types of the objects those methods make.
    pub(crate) objects: Vec<TyId>,
    /// Types the program serializes (`JSON.stringify`), as the demand for generated code tells.
    written: Vec<TyId>,
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Into { from, to, whole, over }
    Whole { into, generic, to, methods, objects, written }
}

impl Whole {
    /// Does an object literal spread an instance whose type hides keys? What the program shows of
    /// such a copy is looked for in all of its bodies at once, also those of its packages.
    pub(crate) fn hides(&self) -> bool {
        (self.into.iter().chain(&self.generic)).any(|i| i.whole)
    }

    /// An object of type `to` takes the keys that objects of the types `from` have and these lack.
    pub(crate) fn kept_into(&mut self, from: &[DefId], to: TyId) {
        let (whole, over) = (false, false);
        self.into.extend(from.iter().map(|&from| Into {
            from,
            to,
            whole,
            over,
        }));
    }

    /// A literal of type `to` spreads an instance of class `from`, whose type hides keys.
    pub(crate) fn whole_into(&mut self, from: DefId, to: TyId, over: bool) {
        let whole = true;
        self.into.push(Into {
            from,
            to,
            whole,
            over,
        });
    }

    /// [`Self::whole_into`], or without `whole` [`Self::kept_into`], of a spread of generic code.
    pub(crate) fn generic_into(&mut self, from: DefId, to: TyId, (whole, over): (bool, bool)) {
        self.generic.push(Into {
            from,
            to,
            whole,
            over,
        });
    }

    /// An object of generic code made as `from` ([`Self::generic_into`]) is made as `to` instead.
    pub(crate) fn generic_made_as(&mut self, from: TyId, to: TyId) {
        let made = self.generic.iter().filter(|i| i.to == from);
        let made: Vec<Into> = made.map(|i| Into { to, ..i.clone() }).collect();
        self.generic.extend(made);
    }

    /// What the spreads of generic code take keys of, with what each gives them to.
    pub(crate) fn generic_kept(&self) -> impl Iterator<Item = (DefId, TyId)> + '_ {
        (self.generic.iter().filter(|i| !i.whole)).map(|i| (i.from, i.to))
    }
}

/// Finds the copies the program shows, and makes what lowering needs for them. `written`: types it
/// serializes, found since the last time.
pub(crate) fn find(cx: &mut Ctx, written: &[TyId]) {
    if !cx.whole.hides() {
        return;
    }
    cx.whole.written.extend_from_slice(written);
    let (to, classes) = shown(cx);
    let known = &cx.whole;
    let to: Vec<TyId> = to.into_iter().filter(|t| !known.to.contains(t)).collect();
    let new = |d: &DefId| !known.methods.contains_key(d);
    let classes: Vec<DefId> = classes.into_iter().filter(new).collect();
    if to.is_empty() && classes.is_empty() {
        return;
    }
    cx.demand_std(HOOKS[hook_index::extra_from].module());
    if classes.iter().any(|&d| cx.may_be_given_keys(d)) {
        cx.demand_std(HOOKS[hook_index::any_to_record_any].module());
    }
    cx.whole.to.extend(to);
    for d in classes {
        if let Some(m) = cx.whole_method(d) {
            crate::body::lazy_std::mark_live(cx, m.0);
            cx.whole.methods.insert(d, m);
        }
    }
    crate::body::lazy_std::reach(cx);
}

/// Would [`find`] find something else in the bodies as they are now?
pub(crate) fn differ(cx: &mut Ctx) -> bool {
    let (to, classes) = match cx.whole.hides() {
        true => shown(cx),
        false => Default::default(),
    };
    let known = &cx.whole;
    to.len() != known.to.len()
        || to.iter().any(|t| !known.to.contains(t))
        || classes.iter().any(|d| !known.methods.contains_key(d))
}

/// The types of the copies the program shows, and the classes these are of.
fn shown(cx: &mut Ctx) -> (Vec<TyId>, Vec<DefId>) {
    let into = [&cx.whole.into[..], &cx.whole.generic].concat();
    let looks = looks(cx);
    let mut takes = Takes::of(cx, &into);
    let mut found = Found {
        keys: Alike::of(cx, &looks.keys),
        held: HeldBy::default(),
    };
    let over: FxHashSet<TyId> = (into.iter().filter(|j| j.whole && j.over))
        .map(|j| j.to)
        .collect();
    let mut out: Vec<TyId> = vec![];
    let mut asked: FxHashSet<TyId> = FxHashSet::default();
    for i in into.iter().filter(|i| i.whole) {
        if !asked.insert(i.to) {
            continue;
        }
        if over.contains(&i.to) || seen(cx, i.to, &mut takes, &looks, &mut found) {
            out.push(i.to);
        }
    }
    let shows: FxHashSet<TyId> = out.iter().copied().collect();
    let mut classes: Vec<DefId> = (into.iter())
        .filter(|i| i.whole && shows.contains(&i.to))
        .map(|i| i.from)
        .collect();
    classes.sort_unstable();
    classes.dedup();
    (out, classes)
}

/// What the program looks at.
struct Looks {
    /// Values of these types, whatever they hold.
    held: Vec<TyId>,
    /// Objects of these types, for a key.
    keys: Vec<TyId>,
    /// A value of a type parameter, for a key: it may be any object.
    any: bool,
}

/// The looks of the program's own code. A value given to a generic function that looks at one of
/// its type parameter counts as looked at.
fn looks(cx: &Ctx) -> Looks {
    let mut held: FxHashSet<TyId> = cx.whole.written.iter().copied().collect();
    let mut keys = FxHashSet::default();
    let mut any = false;
    let std: FxHashSet<FileId> = (cx.modules.iter().filter(|m| m.is_std))
        .map(|m| m.file)
        .collect();
    for &(t, at, how) in &cx.object_copies.seen {
        let param = cx.ty.mentions_param(t) && !std.contains(&at.file);
        let shows = match how {
            Seen::Printed | Seen::Serialized | Seen::Keys | Seen::Dynamic(_) => held.insert(t),
            Seen::Spread(None) | Seen::In(_) | Seen::InAny | Seen::Read(_) | Seen::ReadAny => {
                keys.insert(t)
            }
            Seen::Spread(Some(_)) | Seen::Identity | Seen::Key | Seen::FromDynamic => false,
        };
        any |= shows && param;
    }
    let mut generic = Generic::default();
    for d in (cx.unit_base..cx.info.len() as u32).map(DefId) {
        let module = match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => f.module,
            DefInfo::Global(g) => g.module,
            DefInfo::Adt(a) => a.module,
            _ => continue,
        };
        if cx.modules.get(module).is_none_or(|m| m.is_std) {
            continue;
        }
        each_look(cx, d, &mut |look| match look {
            Look::At(t) => {
                // A type each instantiation has (the rest of a `T`): it may be any object.
                any |= cx.ty.mentions_param(t)
                    && (cx.ty).any_in(t, &mut |_, k| matches!(k, TyKind::Op(..)));
                held.insert(t);
            }
            Look::Given(f, targs) => {
                if targs.iter().any(|t| !held.contains(t)) && generic.shows(cx, f) {
                    held.extend(targs);
                }
            }
            Look::Closure(_) => {}
        });
    }
    let sorted = |s: FxHashSet<TyId>| {
        let mut v: Vec<TyId> = s.into_iter().collect();
        v.sort_unstable();
        v
    };
    let (held, keys) = (sorted(held), sorted(keys));
    Looks { held, keys, any }
}

/// What an expression does that may look at a value.
enum Look<'e> {
    /// It prints a value of this type or converts one to an `any`.
    At(TyId),
    /// It calls or names this generic function at these types.
    Given(DefId, &'e [TyId]),
    /// It makes this closure.
    Closure(DefId),
}

/// Gives `f` each look of definition `d`'s code.
fn each_look(cx: &Ctx, d: DefId, f: &mut dyn FnMut(Look)) {
    let any = cx.any.and_then(|a| a.imp);
    let mut look = |e: &Expr| match &e.kind {
        E::ToDyn { expr, impl_index } if Some(*impl_index) == any => f(Look::At(expr.ty)),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Print | Intrinsic::PrintErr),
            args,
        } => (args.iter()).for_each(|a| f(Look::At(a.ty))),
        E::Call {
            callee: Callee::Def(d, targs),
            ..
        }
        | E::FnRef(d, targs)
            if !targs.is_empty() =>
        {
            f(Look::Given(*d, targs))
        }
        E::Closure(c) => f(Look::Closure(*c)),
        _ => {}
    };
    visit_ref::def_exprs(cx, d, &mut look);
}

/// Which generic functions look at a value of a type parameter of theirs, themselves or in one they
/// give it to: read for those asked about alone.
#[derive(Default)]
struct Generic {
    /// Whether each does itself, and the functions it gives one to.
    facts: FxHashMap<DefId, (bool, Vec<DefId>)>,
}

impl Generic {
    fn shows(&mut self, cx: &Ctx, d: DefId) -> bool {
        let (mut todo, mut met) = (vec![d], FxHashSet::default());
        while let Some(d) = todo.pop() {
            if !met.insert(d) {
                continue;
            }
            let (shows, next) = self.facts.entry(d).or_insert_with(|| Self::read(cx, d));
            if *shows {
                return true;
            }
            todo.extend(next.iter().copied());
        }
        false
    }

    fn read(cx: &Ctx, d: DefId) -> (bool, Vec<DefId>) {
        // What a generated function's code does with it isn't written yet: it serializes it.
        if cx.generator_of(d).is_some() {
            return (true, vec![]);
        }
        let (mut shows, mut next) = (false, vec![]);
        each_look(cx, d, &mut |look| match look {
            Look::At(t) => shows |= cx.ty.mentions_param(t),
            Look::Given(f, targs) if targs.iter().any(|&t| cx.ty.mentions_param(t)) => next.push(f),
            Look::Closure(c) => next.push(c),
            Look::Given(..) => {}
        });
        (shows, next)
    }
}

/// Which objects take the keys of one of a type: the spreads of [`Whole::into`] that aren't of a class
/// whose type hides some.
struct Takes {
    /// The type of the object the keys are of, by the number of the spread.
    from: Vec<TyId>,
    alike: Alike,
    /// The spreads by the object type they are of, whatever its arguments.
    of: FxHashMap<DefId, Vec<usize>>,
    into: Vec<TyId>,
}

impl Takes {
    fn of(cx: &mut Ctx, into: &[Into]) -> Takes {
        let (mut from, mut to) = (vec![], vec![]);
        let mut of: FxHashMap<DefId, Vec<usize>> = FxHashMap::default();
        for i in into.iter().filter(|i| !i.whole) {
            of.entry(i.from).or_default().push(to.len());
            to.push(i.to);
            // One with type parameters is no type without arguments: told by `of` alone.
            let plain = (cx.adt(i.from)).is_some_and(|a| a.generics.names.is_empty());
            from.push(match plain {
                true => cx.ty.intern(TyKind::Adt(i.from, vec![])),
                false => cx.ty.never,
            });
        }
        let alike = Alike::of(cx, &from);
        Takes {
            from,
            alike,
            of,
            into: to,
        }
    }

    /// The types of the objects that take the keys of a `t`.
    fn takers(&mut self, cx: &mut Ctx, t: TyId) -> Vec<TyId> {
        let mut found = self.alike.like(cx, &self.from, 0, t);
        found.retain(|&n| self.from[n] != cx.ty.never);
        if let TyKind::Adt(d, _) = cx.ty.kind(t) {
            found.extend(self.of.get(d).into_iter().flatten());
        }
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|n| self.into[n]).collect()
    }
}

/// What [`seen`] found of the looks, for all it is asked about.
struct Found {
    keys: Alike,
    held: HeldBy,
}

/// Does the program look at an object of type `to`, or at one that takes its keys?
fn seen(cx: &mut Ctx, to: TyId, takes: &mut Takes, looks: &Looks, found: &mut Found) -> bool {
    if looks.any {
        return true;
    }
    let mut reached = vec![to];
    let mut at = 0;
    while let Some(&t) = reached.get(at) {
        at += 1;
        if looked_at(cx, t, looks, found) {
            return true;
        }
        for into in takes.takers(cx, t) {
            if !reached.contains(&into) {
                reached.push(into);
            }
        }
    }
    false
}

/// Does the program look at an object of type `t`?
fn looked_at(cx: &mut Ctx, t: TyId, looks: &Looks, found: &mut Found) -> bool {
    if !found.keys.like(cx, &looks.keys, 0, t).is_empty()
        || found.held.any_may_hold(cx, &looks.held, t)
    {
        return true;
    }
    // Its fields' names tell then ([`may_be`]).
    if !cx.ty.mentions_param(t) {
        return false;
    }
    crate::check_work::add_left_out((looks.held.len() + looks.keys.len()) as u64);
    let mut is = |cx: &mut Ctx, x: TyId| may_be(cx, x, t);
    let mut held = Holders::default();
    looks.keys.iter().any(|&k| is(cx, k)) || looks.held.iter().any(|&h| held.holds(cx, h, &mut is))
}

/// Is `x` the object type `t`, or an instance of it: which type that is isn't known here, so any
/// with the same fields?
fn may_be(cx: &mut Ctx, x: TyId, t: TyId) -> bool {
    if related(cx, x, t) {
        return true;
    }
    let names = |cx: &Ctx, t: TyId| match cx.ty.kind(t) {
        TyKind::Adt(d, _) => {
            (cx.adt(*d)).map(|a| Vec::from_iter(a.fields.iter().map(|f| f.name.clone())))
        }
        _ => None,
    };
    cx.ty.mentions_param(t) && names(cx, x).is_some_and(|x| names(cx, t) == Some(x))
}
