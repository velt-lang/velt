//! The [`Said`] of all functions of a kept check, and what is new to them in a save.

use std::cell::Cell;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::locks::by_ids;
use super::{About, Counted, Fact, Known, Said};
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::kept_rules::checks;

/// What every function of the kept check says ([`Said`]).
pub(crate) struct Record {
    said: FxHashMap<DefId, Said>,
    /// The functions in it, in order.
    fns: Vec<DefId>,
    locks: Counted,
    known: Rc<Known>,
    /// What it is compared with, in a compiler that compares ([`checks`]).
    by_ids: Option<ByIds>,
    /// Which of `fns` is looked at next ([`Record::still_holds`]).
    next: Cell<usize>,
}

/// How many functions a save looks at to see that the record is of this program.
const LOOKED_AT: usize = 4;

/// Why, where a function the edit left alone says something else than the record has: then nothing of the kept
/// check is to be gone by (`crate::kept_rules::mistrusted`).
pub(crate) const MIXED_UP: &str = "the kept check isn't of this program";

const NEW_FUNCTION: &str = "a function that wasn't there";

/// Whether those `asked` about are in question: what is said of std's generic code is only in a program that
/// converts an `any` to a type parameter somewhere, `generic`.
fn asked(generic: bool) -> impl Fn(About) -> bool {
    move |about| generic || about != About::OfStd
}

impl Record {
    /// `known`: the numbers given before.
    pub(crate) fn of(cx: &mut Ctx, fns: &[DefId], mut known: Known) -> Record {
        let said: FxHashMap<DefId, Said> = (fns.iter())
            .map(|d| (*d, Said::of(cx, *d, &mut known)))
            .collect();
        crate::timings::say(|| {
            let facts: usize = said.values().map(|s| s.locks_after_modes.len()).sum();
            let (n, names, numbers) = (said.len(), known.one_name, known.one_number);
            format!("kept: {n} functions say {facts} things of locks; {names} definitions have another's name, {numbers} names or types another's number")
        });
        let known = Rc::new(known);
        Record {
            by_ids: checks().then(|| ByIds::of(cx, fns, &known)),
            locks: Counted::of(said.values().map(|s| &*s.locks_after_modes)),
            said,
            fns: fns.to_vec(),
            known,
            next: Cell::new(0),
        }
    }

    /// Why the edit of `other` is one the lock checks have to see, if it is.
    pub(crate) fn news(
        &self,
        cx: &mut Ctx,
        other: &[DefId],
        generic: bool,
    ) -> Option<&'static str> {
        let news = self.by_names(cx, other, generic);
        if let Some(ids) = &self.by_ids {
            assert_eq!(
                news,
                ids.news(cx, other, &self.known, generic),
                "ICE: what the edited functions say of locks is new by names or by numbers alone"
            );
        }
        news
    }

    fn by_names(&self, cx: &mut Ctx, other: &[DefId], generic: bool) -> Option<&'static str> {
        let mut known = Known::over(self.known.clone());
        // A compiler that compares looks at all of them.
        let all = checks();
        let look = if all { self.fns.len() } else { LOOKED_AT };
        let holds = self.still_holds(cx, other, &mut known, look);
        assert!(
            holds || !all,
            "ICE: a function the edit left alone says something else"
        );
        if !holds {
            return Some(MIXED_UP);
        }
        let now: Vec<Said> = (other.iter())
            .map(|d| Said::of(cx, *d, &mut known))
            .collect();
        let was: Option<Vec<&Said>> = other.iter().map(|d| self.said.get(d)).collect();
        let Some(was) = was else {
            return Some(NEW_FUNCTION);
        };
        let edited = was
            .iter()
            .zip(&now)
            .map(|(a, b)| (&*a.locks_after_modes, &*b.locks_after_modes));
        self.locks.news(edited, asked(generic)).map(About::words)
    }

    /// Do `look` functions, others each time, still say what the record has, but for those the edit made
    /// `other`? A record mixed up with another program's costs a cold check, not a wrong answer.
    fn still_holds(&self, cx: &mut Ctx, other: &[DefId], known: &mut Known, look: usize) -> bool {
        let n = self.fns.len();
        let (from, look) = (self.next.get(), look.min(n));
        self.next.set((from + look) % n.max(1));
        (from..from + look)
            .map(|i| self.fns[i % n])
            .filter(|d| !other.contains(d))
            .all(|d| Said::of(cx, d, known) == self.said[&d])
    }

    /// The record with `d` saying something it doesn't.
    #[cfg(test)]
    pub(super) fn mixed_up(mut self, d: DefId) -> Record {
        self.said.entry(d).or_default().locks_after_modes = [About::Made.fact(0)].into();
        self
    }

    /// [`Record::still_holds`] of one save.
    #[cfg(test)]
    pub(super) fn holds_in_a_save(&self, cx: &mut Ctx, other: &[DefId]) -> bool {
        self.still_holds(cx, other, &mut Known::over(self.known.clone()), LOOKED_AT)
    }
}

/// The same by the program's own numbers ([`by_ids`]), which tell all things apart.
struct ByIds {
    said: FxHashMap<DefId, Vec<Fact>>,
    counted: Counted,
}

impl ByIds {
    fn of(cx: &mut Ctx, fns: &[DefId], known: &Rc<Known>) -> ByIds {
        let mut known = Known::over(known.clone());
        let mut names: FxHashMap<Fact, Fact> = FxHashMap::default();
        let mut ids: FxHashMap<Fact, Fact> = FxHashMap::default();
        let mut said: FxHashMap<DefId, Vec<Fact>> = FxHashMap::default();
        for d in fns {
            let both = by_ids(cx, *d, &mut known);
            for &(id, name) in &both {
                let one = *names.entry(id).or_insert(name) == name;
                assert!(
                    one && *ids.entry(name).or_insert(id) == id,
                    "ICE: `{}` says of locks what names and numbers don't tell apart alike",
                    cx.fn_info(*d).name
                );
            }
            said.insert(*d, once(both));
        }
        ByIds {
            counted: Counted::of(said.values().map(|s| &**s)),
            said,
        }
    }

    fn news(
        &self,
        cx: &mut Ctx,
        other: &[DefId],
        known: &Rc<Known>,
        generic: bool,
    ) -> Option<&'static str> {
        let mut known = Known::over(known.clone());
        let now: Vec<Vec<Fact>> = (other.iter())
            .map(|d| once(by_ids(cx, *d, &mut known)))
            .collect();
        let was: Option<Vec<&Vec<Fact>>> = other.iter().map(|d| self.said.get(d)).collect();
        let Some(was) = was else {
            return Some(NEW_FUNCTION);
        };
        let edited = was.iter().zip(&now).map(|(a, b)| (&***a, &**b));
        self.counted.news(edited, asked(generic)).map(About::words)
    }
}

/// The facts by numbers, each once.
fn once(both: Vec<(Fact, Fact)>) -> Vec<Fact> {
    let mut ids: Vec<Fact> = both.into_iter().map(|b| b.0).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}
