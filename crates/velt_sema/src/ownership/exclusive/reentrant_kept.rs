//! What a kept check found of the closures that may be called again while they run ([`super::reentrant`]), kept
//! for a reload (`super::again`).
//!
//! Whether a closure may run again is a walk down the calls from its body: a call of a function value goes on in
//! each value of the program that fits its type, or, through a param of a function called by name, in what the
//! calls of that function give it. So the walk of a library's closure may come to a function of the program that
//! doesn't reach the closure. What the walk goes by of each body it reads is kept as a number ([`said`]), and what
//! the calls of a body give the params that were asked for ([`gives`]). Where the functions that an edit may have
//! changed say and give the same, every closure's answer stands; where one says something else, only the closures
//! whose walk read it are asked again.

use std::hash::BuildHasher;

use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use super::reentrant::{captures, Again, Calls, Given, World};
use super::stores::Stores;
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId};
use crate::visit_ref;

/// The `i`th param of a function.
pub(super) type Place = (DefId, usize);

/// What the walks of a check read, noted on their way.
#[derive(Default)]
pub(super) struct Notes {
    /// The bodies the walk at hand read, and those of each closure asked about.
    pub now: FxHashSet<DefId>,
    pub walks: Vec<(DefId, FxHashSet<DefId>)>,
    /// The params asked for what the calls give them.
    pub places: FxHashSet<Place>,
}

/// The walks of a kept check, and what they went by.
#[derive(Default)]
pub(super) struct Walks {
    /// The bodies read, in order, with what each said.
    bodies: Vec<(DefId, u64)>,
    /// The closures asked about, with a bit for each body its walk read.
    closures: Vec<(DefId, Box<[u64]>)>,
    places: FxHashSet<Place>,
    /// What the calls in each body give those, for the bodies that give one something.
    gave: FxHashMap<DefId, u64>,
    /// The type each function value is called through.
    values: FxHashMap<DefId, u64>,
}

impl Walks {
    /// Of the walks `notes`, made in the program of `w`.
    pub(super) fn of(w: &World, notes: Notes, given: Option<&Given>) -> Walks {
        let Notes { walks, places, .. } = notes;
        let mut read: Vec<DefId> = (walks.iter().flat_map(|(_, r)| r.iter().copied()))
            .collect::<FxHashSet<_>>()
            .into_iter()
            .collect();
        read.sort_unstable();
        let at: FxHashMap<DefId, usize> = read.iter().enumerate().map(|(i, d)| (*d, i)).collect();
        let bits = |of: FxHashSet<DefId>| {
            let mut bits = vec![0u64; read.len().div_ceil(64)].into_boxed_slice();
            of.iter()
                .for_each(|d| bits[at[d] / 64] |= 1 << (at[d] % 64));
            bits
        };
        crate::timings::say(|| {
            let (bodies, closures) = (read.len(), walks.len());
            let bytes = closures * bodies.div_ceil(64) * 8 + bodies * 16;
            format!(
                "kept: the walks of {closures} closures over {bodies} bodies, {} kB",
                bytes / 1000
            )
        });
        let closures = walks.into_iter().map(|(d, of)| (d, bits(of))).collect();
        let givers = given.into_iter().flat_map(|g| g.givers(&places));
        let gave = (givers.map(|d| (d, gives(w.cx, d, &places))))
            .filter(|(_, n)| *n != 0)
            .collect();
        let values = w.stores.values().iter();
        Walks {
            bodies: read.iter().map(|d| (*d, said(w, *d))).collect(),
            closures,
            gave,
            values: values.map(|d| (*d, called_as(w.cx, *d))).collect(),
            places,
        }
    }

    /// The closures outside `reach` to ask again, where the functions `other`, all in `reach`, are other than in
    /// the kept check and `reach` are those that reach one, with the closures of each. `Err`: every closure, and
    /// why.
    fn asked_again(
        &self,
        w: &World,
        other: &[DefId],
        reach: &FxHashSet<DefId>,
    ) -> Result<FxHashSet<DefId>, &'static str> {
        let as_another = |d: &DefId| {
            let was = self.values.get(d);
            was.is_some_and(|was| *was != called_as(w.cx, *d))
        };
        if reach.iter().any(as_another) {
            return Err("a function value of another type");
        }
        let gives_another = |d: &DefId| {
            let was = self.gave.get(d).copied().unwrap_or(0);
            was != gives(w.cx, *d, &self.places)
        };
        if !self.places.is_empty() && other.iter().any(gives_another) {
            return Err("what a call gives a function");
        }
        let mut news = vec![0u64; self.bodies.len().div_ceil(64)];
        for d in reach {
            if let Ok(i) = self.bodies.binary_search_by_key(d, |b| b.0) {
                let is_new = self.bodies[i].1 != said(w, *d);
                news[i / 64] |= u64::from(is_new) << (i % 64);
            }
        }
        let read_one = |bits: &[u64]| bits.iter().zip(&news).any(|(a, b)| a & b != 0);
        Ok((self.closures.iter())
            .filter(|(d, bits)| !reach.contains(d) && read_one(bits))
            .map(|(d, _)| *d)
            .collect())
    }
}

/// The captures of `was`, of which `walks` were made, in the program of a reload in which `other` are other
/// functions and `reach`, with the closures of each, those that reach one: those of the closures in `reach`, and
/// how many others were asked. `Err` where one of another closure is another.
pub(super) fn captures_again(
    cx: &mut Ctx,
    (was, walks): (&Again, &Walks),
    stores: &Stores,
    (other, reach): (&[DefId], &FxHashSet<DefId>),
) -> Result<(Again, String), &'static str> {
    let asked = walks.asked_again(&World::of(cx, stores, None), other, reach);
    let mut fns = cx.unit_fns();
    let told = match &asked {
        Ok(asked) => {
            fns.retain(|d| reach.contains(d) || asked.contains(d));
            asked.len().to_string()
        }
        Err(why) => format!("each, {why}"),
    };
    crate::timings::say(|| format!("kept: closures asked for captures: {told}"));
    let again = captures(cx, stores, &fns, None);
    let same = match &asked {
        Ok(asked) => asked.iter().all(|d| again.same_of(was, *d)),
        Err(_) => again.same_but_for(was, reach),
    };
    match same {
        true => Ok((again.of_only(reach), told)),
        false => Err("other captures a closure changes while it runs"),
    }
}

/// What the walks go by of function `d`, as a number: may it run code not known where it is called, and what
/// does its body call, by name, through a type, and through a param.
fn said(w: &World, d: DefId) -> u64 {
    let sets = (
        w.cx.runs_code.contains(&d),
        w.cx.reaches_writes.contains(&d),
        w.stores.runs_of(d).is_some(),
    );
    let calls = match &w.cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => {
            let named = w.cx.fn_info(d).kind != FnKind::Closure;
            let mut calls = Calls::of(w, d, f, named);
            calls.asked = Some(vec![]);
            visit_ref::block(&f.body.block, &mut calls);
            let (mut callees, mut asked) = (calls.callees, calls.asked.unwrap_or_default());
            callees.sort_unstable();
            callees.dedup();
            asked.sort_unstable();
            asked.dedup();
            Some((calls.other, callees, asked))
        }
        _ => None,
    };
    FxBuildHasher.hash_one((sets, calls))
}

/// What the calls in the body of `d` give the params `places`, as a number: 0 for nothing.
fn gives(cx: &Ctx, d: DefId, places: &FxHashSet<Place>) -> u64 {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return 0;
    };
    let mut given = Given::default();
    visit_ref::block(&f.body.block, &mut given);
    match given.of_places(places) {
        of if of.is_empty() => 0,
        of => FxBuildHasher.hash_one(of) | 1,
    }
}

/// What tells which calls of a function value may run `d` (`super::fitting`), as a number.
fn called_as(cx: &Ctx, d: DefId) -> u64 {
    let info = cx.fn_info(d);
    let params: Vec<_> = info.params.iter().map(|p| p.ty).collect();
    FxBuildHasher.hash_one((params, info.ret, info.rest))
}
