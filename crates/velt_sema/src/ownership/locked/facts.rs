//! The facts about types that the walks over the bodies behind a lock ask for.

use rustc_hash::FxHashMap;

use super::gives::{results, Results};
use super::regions::holds_shared;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, ExprKind as E, TyId};

/// Where [`reach`] and the summary walk (`super::summary`) read the facts about a body's types:
/// `Ctx`, which computes them as asked (interning types and filling caches, so the body is taken
/// out of `Ctx::defs` meanwhile), or [`TypeFacts`] learned beforehand, so the body is read in
/// place (a finished unit's, in a check by units: `crate::units`).
pub(super) trait Facts {
    /// Copy values and strings reach nothing.
    fn inert(&mut self, t: TyId) -> bool;
    /// Does a value of call type `t` hold a promise ([`Ctx::holds_promise`])?
    fn holds_promise(&mut self, t: TyId) -> bool;
    /// May a value of argument type `t` hold a shared value ([`holds_shared`])?
    fn holds_shared(&mut self, t: TyId) -> bool;
    fn structured_clone(&self) -> Option<DefId>;
    /// Where the result of function `g` comes from (`super::gives`).
    fn results(&mut self, _g: DefId) -> Results {
        Results::Any
    }
}

impl Facts for Ctx<'_> {
    fn inert(&mut self, t: TyId) -> bool {
        self.is_copy(t) || self.is_string_value(t)
    }

    fn holds_promise(&mut self, t: TyId) -> bool {
        Ctx::holds_promise(self, t)
    }

    fn holds_shared(&mut self, t: TyId) -> bool {
        holds_shared(self, t)
    }

    fn structured_clone(&self) -> Option<DefId> {
        self.prelude_fn("structuredClone")
    }

    fn results(&mut self, g: DefId) -> Results {
        results(self, g)
    }
}

/// `Ctx`, but that of no function of the library it is told which argument its result is a part of.
pub(super) struct Plain<'a, 'm>(pub(super) &'a mut Ctx<'m>);

impl Facts for Plain<'_, '_> {
    fn inert(&mut self, t: TyId) -> bool {
        self.0.inert(t)
    }

    fn holds_promise(&mut self, t: TyId) -> bool {
        self.0.holds_promise(t)
    }

    fn holds_shared(&mut self, t: TyId) -> bool {
        holds_shared(self.0, t)
    }

    fn structured_clone(&self) -> Option<DefId> {
        self.0.structured_clone()
    }

    fn results(&mut self, g: DefId) -> Results {
        match results(self.0, g) {
            Results::Args(_) => Results::Any,
            of => of,
        }
    }
}

/// The facts about the types of some bodies, learned beforehand ([`Facts`]).
pub(super) struct TypeFacts {
    inert: FxHashMap<TyId, bool>,
    /// For the types of calls.
    promise: FxHashMap<TyId, bool>,
    /// For the types of call arguments.
    shared: FxHashMap<TyId, bool>,
    structured_clone: Option<DefId>,
}

impl TypeFacts {
    pub(super) fn new(cx: &Ctx) -> Self {
        TypeFacts {
            inert: FxHashMap::default(),
            promise: FxHashMap::default(),
            shared: FxHashMap::default(),
            structured_clone: cx.prelude_fn("structuredClone"),
        }
    }

    /// Learn the facts about the types in function `d`'s body.
    /// A `new` is walked as the call of its constructor (`Dispatch::as_ctor_call`), with the
    /// unit type for the call's and the new object as an argument in front of the others.
    pub(super) fn learn(&mut self, cx: &mut Ctx, dispatch: &super::dispatch::Dispatch, d: DefId) {
        let (mut all, mut calls, mut args) = (vec![], vec![], vec![]);
        let Some(Def::Fn(f)) = cx.defs.get(d.0 as usize).and_then(|x| x.as_ref()) else {
            return;
        };
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            all.push(e.ty);
            match &e.kind {
                E::Call { args: xs, .. } => {
                    calls.push(e.ty);
                    args.extend(xs.iter().map(|x| x.ty));
                }
                E::New { args: xs, .. } => {
                    if let Some((unit, made)) = dispatch.ctor_call_types(e.span) {
                        // They are of the call and its first argument, which no node here has.
                        all.extend([unit, made]);
                        calls.push(unit);
                        args.push(made);
                        args.extend(xs.iter().map(|x| x.ty));
                    }
                }
                _ => {}
            }
        });
        for t in all {
            self.inert.entry(t).or_insert_with(|| Facts::inert(cx, t));
        }
        for t in calls {
            self.promise
                .entry(t)
                .or_insert_with(|| Facts::holds_promise(cx, t));
        }
        for t in args {
            self.shared
                .entry(t)
                .or_insert_with(|| Facts::holds_shared(cx, t));
        }
    }
}

/// `Ctx`'s answers, each asked for once: a body asks about the types of its expressions again and
/// again, and the bodies of a program about the same ones.
pub(super) struct Remembered<'a, 'c, 'm> {
    pub(super) cx: &'a mut Ctx<'c>,
    pub(super) facts: &'m mut TypeFacts,
}

impl Facts for Remembered<'_, '_, '_> {
    fn inert(&mut self, t: TyId) -> bool {
        let cx = &mut *self.cx;
        *(self.facts.inert.entry(t)).or_insert_with(|| {
            crate::check_work::add_lock_steps(1);
            Facts::inert(cx, t)
        })
    }

    fn holds_promise(&mut self, t: TyId) -> bool {
        let cx = &mut *self.cx;
        *(self.facts.promise.entry(t)).or_insert_with(|| {
            crate::check_work::add_lock_steps(1);
            Facts::holds_promise(cx, t)
        })
    }

    fn holds_shared(&mut self, t: TyId) -> bool {
        let cx = &mut *self.cx;
        *(self.facts.shared.entry(t)).or_insert_with(|| {
            crate::check_work::add_lock_steps(1);
            Facts::holds_shared(cx, t)
        })
    }

    fn structured_clone(&self) -> Option<DefId> {
        self.facts.structured_clone
    }

    fn results(&mut self, g: DefId) -> Results {
        results(self.cx, g)
    }
}

impl Facts for TypeFacts {
    fn inert(&mut self, t: TyId) -> bool {
        *self
            .inert
            .get(&t)
            .expect("ICE: a type the summary walk did not learn")
    }

    fn holds_promise(&mut self, t: TyId) -> bool {
        *self
            .promise
            .get(&t)
            .expect("ICE: a call type the summary walk did not learn")
    }

    fn holds_shared(&mut self, t: TyId) -> bool {
        *self
            .shared
            .get(&t)
            .expect("ICE: an argument type the summary walk did not learn")
    }

    fn structured_clone(&self) -> Option<DefId> {
        self.structured_clone
    }
}
