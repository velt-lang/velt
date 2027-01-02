//! Functions whose address the program took and that the running version hasn't, or has no use for: a handler that was
//! taken out, a component's. A value may hold one, and go on calling its old code with no word.
//!
//! How many values live is known of a closure that captures something, by its environment (`Facts::leaving`). One that
//! captures nothing has none. But a value calls it through the function's trampoline, whose slot stays: once the
//! program had its time to let go ([`DevSession::watch_gone`]) the slot leads to a stub that notes a call and goes on
//! to the old code (`entry_stubs`). So it is known when old code runs on ([`DevSession::gone_that_runs`]), and whoever
//! restarts the program then ([`DevSession::restarts_behind`]) need not do so at the save. No other function's slot is
//! touched.
//!
//! What a call doesn't tell is code that runs already: an async function or a generator that waits goes on by its
//! step, and a loop calls and calls ([`stands`]). Where such a one is gone, the save restarts the program.

use super::facts::Facts;
use super::running::Running;
use super::{classify, roles, DevSession};

/// One of them, and whether its calls are noted.
struct Old {
    key: String,
    watched: bool,
}

/// Those of all versions before the running one.
#[derive(Default)]
pub(super) struct Gone(Vec<Old>);

/// May code of one of the functions of `old` that are `gone` run on without a call of it?
pub(super) fn stands(old: &Facts, gone: impl Fn(&str) -> bool) -> Option<&String> {
    let own = |k: &str| !old.unused.contains(k) && !roles::is_of_std(k) && !roles::is_pinned(k);
    let steps = |k: &str| old.funcs.get(&roles::step_of(k));
    let stands = |k: &str, runs_on: bool| runs_on || steps(k).is_some_and(|s| s.runs_on);
    (old.funcs.iter())
        .filter(|(k, f)| stands(k, f.runs_on) && own(k) && gone(k) && !classify::leaves(old, k))
        .map(|(k, _)| k)
        .min()
}

impl DevSession {
    /// A version is in place that hasn't the functions `keys`, whose address the one before it took.
    pub(super) fn gone_are(&mut self, keys: Vec<String>) {
        let facts = self.running.as_ref().map(|r| &r.facts);
        let back =
            |k: &str| facts.is_some_and(|f| f.funcs.contains_key(k) && !f.unused.contains(k));
        let new = keys.into_iter().map(|key| Old {
            key,
            watched: false,
        });
        self.gone.0.extend(new);
        self.gone.0.retain(|old| !back(&old.key));
        self.gone.0.iter_mut().for_each(|old| old.watched = false);
    }

    /// `next`, which takes the place of the running version, and the functions values may call that it hasn't.
    pub(super) fn gone_from(
        &self,
        mut next: Running,
        same_sources: bool,
    ) -> (Running, Vec<String>) {
        next.facts.notes_gone = self.restarts_behind;
        let gone = |k: &str| classify::is_gone(&next.facts, k);
        let old = self.running.as_ref().filter(|_| !same_sources);
        let gone = old.map(|old| classify::given_away(&old.facts, &gone).cloned().collect());
        (next, gone.unwrap_or_default())
    }

    /// Is there a function that a version before the running one gave away, and that is gone?
    pub fn has_gone(&self) -> bool {
        !self.gone.0.is_empty()
    }

    /// From now on a call of one of them is noted.
    pub fn watch_gone(&mut self) {
        for old in self.gone.0.iter_mut().filter(|old| !old.watched) {
            let slot = self.slots.get(&old.key);
            old.watched = slot.is_none_or(|(slot, _)| slot.words().watch());
        }
    }

    /// One of them that was called since ([`Self::watch_gone`]), by its name.
    pub fn gone_that_runs(&self) -> Option<String> {
        let called = |key: &str| {
            let slot = self.slots.get(key);
            slot.is_some_and(|(slot, _)| slot.words().was_called())
        };
        let old = self.gone.0.iter().find(|o| o.watched && called(&o.key))?;
        Some(roles::display(roles::within(&old.key)))
    }
}
