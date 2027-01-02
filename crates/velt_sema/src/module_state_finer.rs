//! A closer look at what a lock's callback may run without naming it, for a program that would be
//! refused by the first one (module_state.rs). That one reads each body by itself: a value of a type
//! parameter may be of any class there, and an `any` may hold an object of any. So one class of the
//! program whose `[Symbol.dispose]()` uses a module's `let` refused every callback of a generic
//! function, a library's too. Here a type parameter is what the program calls the function with, and an
//! `any` holds objects of the classes the program makes dynamic
//! (`crate::ownership::dynamic_classes`). Both read the whole program, which most need not pay for.

use rustc_hash::{FxHashMap, FxHashSet};

use super::any_uses::SeenAs;
use super::facts::{self, Facts};
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId};
use crate::ownership::MadeWith;
use crate::replaced_holders::implicit::{weak_entries, Implicit};

pub(super) struct Finer {
    made: MadeWith,
    /// The classes an object held as an `any` may be of, with those above each; `None`: any.
    held: Option<FxHashSet<DefId>>,
    im: Implicit,
    /// An object made from a literal is no other (module_state_made.rs).
    pub(super) literals: bool,
}

/// The facts of every body, as `facts::scan` has them, by what the whole program tells. `literals`: also by
/// which objects are made from literals. That look counts a union's members where the others don't, so it
/// only ever takes back what they refuse.
pub(super) fn facts(cx: &mut Ctx, literals: bool) -> (FxHashMap<DefId, Facts>, SeenAs) {
    // An edit anywhere may change what the program makes, not only one below a lock.
    cx.rules.forget_locks();
    // A type that can't be for some type argument (`keyof I` where a program has `void` for `I`) says so
    // where it is written out. One only written out here is none of the program's: a method nobody calls
    // with that.
    let told = cx.diags.len();
    let made = crate::ownership::made_with(cx);
    let weak = weak_entries(cx);
    let captures = captures(cx, &made);
    let held = made.held.as_ref().map(|h| with_bases(cx, &h.classes));
    let functions = made.held.as_ref().is_some_and(|h| h.functions);
    let dynamic = held.as_ref().map(|of| (of, functions));
    let im = Implicit::new(cx, weak).known(cx, captures, dynamic);
    let finer = Finer {
        made,
        held,
        im,
        literals,
    };
    let scanned = facts::scan_of(cx, true, Some(&finer));
    let (scanned, _) = scanned.expect("ICE: facts asked for were left out");
    cx.diags.truncate(told);
    let mut facts = scanned.facts;
    super::add_unnamed(cx, &finer.im, &mut facts);
    (facts, scanned.seen_as)
}

/// The types of the values the program's closures capture.
fn captures(cx: &mut Ctx, made: &MadeWith) -> Vec<TyId> {
    let mut generic = vec![];
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let locals = (f.captures.iter()).filter_map(|c| f.body.locals.get(c.inner.0 as usize));
        generic.extend(locals.map(|l| (DefId(i as u32), l.ty)));
    }
    let mut all: Vec<TyId> = (generic.into_iter())
        .flat_map(|(d, t)| made.types_in(cx, d, t))
        .collect();
    all.sort_unstable();
    all.dedup();
    all
}

fn with_bases(cx: &Ctx, of: &FxHashSet<DefId>) -> FxHashSet<DefId> {
    let mut all = FxHashSet::default();
    for &d in of {
        let mut next = Some(d);
        while let Some(d) = next.filter(|&d| all.insert(d)) {
            let base = cx.adt(d).and_then(|a| a.base);
            next = base.and_then(|b| cx.class_of(b)).map(|(d, _)| d);
        }
    }
    all
}

impl Finer {
    /// May an object that is held as an `any` have method `m`?
    pub(super) fn in_any(&self, cx: &Ctx, m: DefId) -> bool {
        let (Some(held), Some(owner)) = (&self.held, cx.fn_info(m).owner) else {
            return true;
        };
        held.contains(&owner)
    }

    /// Makes the types with type parameters in `facts` those the program has in their place.
    pub(super) fn settle(&self, cx: &mut Ctx, facts: &mut FxHashMap<DefId, Facts>) {
        // In order, as the types met for the first time are numbered.
        let mut all: Vec<(DefId, &mut Facts)> = facts.iter_mut().map(|(d, f)| (*d, f)).collect();
        all.sort_unstable_by_key(|(d, _)| *d);
        for (d, f) in all {
            for of in [&mut f.tys, &mut f.ends] {
                let generic = (of.iter().copied()).filter(|&t| cx.has_type_params(t));
                let mut generic: Vec<TyId> = generic.collect();
                generic.sort_unstable();
                for t in generic {
                    of.remove(&t);
                    for t in self.made.types_in(cx, d, t) {
                        // What a function captured ends with it.
                        of.extend(self.im.captured_in(cx, t));
                        of.insert(t);
                    }
                }
            }
        }
    }
}
