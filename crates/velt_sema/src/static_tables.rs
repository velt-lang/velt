//! Which classes' objects answer for the class's static members (`body/expr/class_statics.rs`).
//!
//! One `x.constructor` of an `any` makes the object of every class of the program. An answer for
//! the static members holds each as an `any`: each may then be called with anything, which
//! changes what the program's own calls of it may be given, throw and take to another task. So a
//! class has it only where the program can get to its object: the program names the class where an
//! `any` is expected, or an object of the class may be in a dynamic value
//! (`ownership/local_async/dynamic_classes.rs`), whose `constructor` it is. And only where it does
//! more with the object than compare it ([`kept`]): `v.constructor === Shape` asks for no member.
//!
//! Both are only known once the bodies are checked. They take a class as out of reach, and no
//! body asks: only the class's object differs. So [`decide`] asks right after them, before any pass
//! has seen the objects, and makes those of the classes in reach answer: until no more are found,
//! as an answer holds the static members, which may be objects of other classes.
//!
//! The local-async pass asks again (`ownership/local_async`), with all code of the program made. A
//! class only it finds in reach starts a round that takes it as such from its start
//! (`lazy_std::Assumed::static_tables`). The object of a class out of reach stops the program with a
//! `TypeError` that names the member asked for: never a wrong value, should the types tell less than
//! what runs. A class only goes from out of reach to in reach, so the rounds end.
//!
//! `VELT_STATICS_ROUND=1` leaves the question to the local-async pass (for the tests, which compare).

mod kept;
mod lowered;

use rustc_hash::FxHashSet;

pub(crate) use lowered::said;

use crate::ctx::Ctx;
use crate::hir::DefId;

/// This round's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct StaticTables {
    /// The keys ([`key`]) of the classes the rounds before found in reach.
    pub(crate) reached: FxHashSet<String>,
    /// The classes with static members whose object doesn't answer for them.
    pub(crate) without: Vec<DefId>,
    /// The program does more with some object `x.constructor` gives than compare it ([`kept`]).
    kept_read: bool,
    /// Those of `without` found in reach.
    pub(crate) late: Vec<DefId>,
    /// The keys of the classes [`decide`] found in reach: known to the rounds something else starts.
    pub(crate) early: Vec<String>,
}

impl StaticTables {
    /// Is there a class whose object is taken as out of reach?
    pub(crate) fn asks(&self) -> bool {
        !self.without.is_empty()
    }
}

/// The key of class `d` that stays the same from round to round: its module and name.
fn key(cx: &Ctx, d: DefId) -> Option<String> {
    let a = cx.adt(d)?;
    Some(format!("{}::{}", cx.modules[a.module].path, a.qual_name))
}

impl Ctx<'_> {
    /// Does the object of class `d`, which has static members, answer for them, as far as this
    /// round assumes (module docs)?
    pub(crate) fn has_static_table(&mut self, d: DefId) -> bool {
        let known = key(self, d).is_some_and(|k| self.objects.static_tables.reached.contains(&k));
        if !known && !self.objects.static_tables.without.contains(&d) {
            self.objects.static_tables.without.push(d);
        }
        known
    }

    /// Is class `d` one whose object doesn't answer for its static members ([`Self::has_static_table`])?
    pub(crate) fn lacks_static_table(&self, d: DefId) -> bool {
        self.objects.static_tables.without.contains(&d)
    }

    /// Finds the classes in reach among those whose objects don't answer ([`StaticTables::late`]).
    /// `held` gives those of which an object may be in a dynamic value (`None`: any may); it isn't
    /// asked where the program keeps no object that `x.constructor` gives.
    pub(crate) fn find_static_tables(
        &mut self,
        held: impl FnOnce(&mut Self) -> Option<FxHashSet<DefId>>,
    ) {
        let kept = kept::find(self, &self.objects.static_tables.without);
        let held = match kept.read {
            true => held(self),
            false => Some(FxHashSet::default()),
        };
        let tables = &mut self.objects.static_tables;
        tables.kept_read = kept.read;
        for &d in &tables.without {
            let reached = kept.named.contains(&d) || held.as_ref().is_none_or(|h| h.contains(&d));
            if reached && !tables.late.contains(&d) {
                tables.late.push(d);
            }
        }
    }
}

/// Once the bodies are checked, before anything reads the classes' objects: those of the classes in
/// reach answer for the static members (module docs).
pub(crate) fn decide(cx: &mut Ctx) {
    let off = std::env::var_os("VELT_STATICS_ROUND").is_some_and(|v| v == "1");
    // A check of std's unit has no program, and one of both units in one context asks in two walks.
    let program = !cx.units || cx.units_stage == crate::units::Stage::App;
    if off || !program || cx.load_refused() {
        return;
    }
    let mut made = false;
    while cx.objects.static_tables.asks() {
        cx.find_static_tables(crate::ownership::dynamic_classes);
        let late = std::mem::take(&mut cx.objects.static_tables.late);
        if late.is_empty() {
            break;
        }
        for &d in &late {
            let key = key(cx, d);
            let tables = &mut cx.objects.static_tables;
            tables.without.retain(|w| *w != d);
            tables.reached.extend(key.clone());
            tables.early.extend(key);
        }
        crate::body::expr::answer_statics(cx, &late);
        made = true;
    }
    if made {
        // What the answers call of std.
        crate::body::lazy_std::reach(cx);
        crate::body::returns::check_deferred(cx);
    }
}

/// Starts a round with the classes the rounds before found in reach.
pub(crate) fn assume(cx: &mut Ctx, reached: &[String]) {
    cx.objects.static_tables.reached = reached.iter().cloned().collect();
}

/// Did this round find classes in reach that it took as out of it? They are added to `reached`.
pub(crate) fn grown(cx: &Ctx, reached: &mut Vec<String>) -> bool {
    for k in &cx.objects.static_tables.early {
        if !reached.contains(k) {
            reached.push(k.clone());
        }
    }
    let before = reached.len();
    for &d in &cx.objects.static_tables.late {
        reached.extend(key(cx, d).filter(|k| !reached.contains(k)));
    }
    reached.len() > before
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    StaticTables { reached, without, kept_read, late, early, }
}
