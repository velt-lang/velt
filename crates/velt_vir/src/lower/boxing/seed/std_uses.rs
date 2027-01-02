//! What the versions of a running program use of std (`stdUsed`).

use std::collections::BTreeSet;

use velt_sema::hir;

use super::CountedSeed;

/// What std's executor notes where it starts without the other workers (std/lang/hooks/sched_workers.velt
/// `startAlone`). No `stdUsed` asks for it: [`CountedSeed::workers_change`] does.
pub(super) const ONE_WORKER: &str = "oneWorker";
/// What std notes of a program with a `spawn`.
pub(super) const SPAWNS: &str = "spawns";

/// Whether a lowering started from a seed. Two that counted the same are equal however they began.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::lower) struct Started(pub(in crate::lower) bool);

impl PartialEq for Started {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Started {}

impl CountedSeed {
    /// Whether the lowering this is of started from another one's seed (and wasn't done again
    /// without it).
    pub fn is_started(&self) -> bool {
        self.started.0
    }

    /// The parts of std (`stdUsed`) that this version of a running program or one before it uses: the next
    /// version's code has them too, as values made by those may be left, and so its check does
    /// (`velt_sema::Loads::std_before`).
    pub fn std_uses(&self) -> Vec<String> {
        let called = self.any_call_keys.iter();
        let mut all: BTreeSet<&str> = called.filter_map(|k| k.strip_prefix('\u{1}')).collect();
        all.extend(self.std_uses.iter().map(String::as_str));
        all.into_iter().map(str::to_string).collect()
    }

    /// The running version started the executor with one worker, as it had no `spawn`
    /// (std/lang/hooks/sched_workers.velt `startAlone`), and `next` has one: the other workers are
    /// started as the executor is.
    pub(super) fn workers_change(&self, next: &Self) -> Option<String> {
        let has = |s: &Self, n: &str| s.std_uses.contains(n);
        (has(self, ONE_WORKER) && !has(self, SPAWNS) && has(next, SPAWNS))
            .then(|| "the program's first `spawn`: its worker threads start with it".to_string())
    }

    /// `program`, the version this is of, and `last`, the one before, say what is used of std.
    pub(in crate::lower) fn uses_std(&mut self, program: &hir::Program, last: Option<&Self>) {
        let had = |n: &&String| !self.std_uses.contains(*n);
        let before = last.into_iter().flat_map(|l| &l.std_uses);
        let new: Vec<String> =
            (program.std_noted.iter().chain(before).filter(had).cloned()).collect();
        // (A change copies a seed that is shared.)
        if !new.is_empty() {
            self.std_uses.extend(new);
        }
    }
}
