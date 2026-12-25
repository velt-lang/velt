//! The marks of functions that can't be kept (`velt_vir::NeverKept`): a build that finds one lowers
//! the function without recording what it asks. Its reason may be gone meanwhile, by an edit somewhere
//! else, which the mark doesn't tell: so each is passed over in one of [`TURNS`] stretches of time,
//! and the function is recorded as a new one. That costs a build a small part of the recording the
//! marks save, and no build is wrong with a mark or without.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use velt_build_cache::versions::VersionId;
use velt_build_cache::Key;

use super::kept_fns::{lock, Lowered, Store};

/// How long a mark is passed over when its turn comes, and how many turns there are: each comes once
/// in about four hours, and at another time every day.
const TURN: Duration = Duration::from_secs(10 * 60);
const TURNS: u64 = 23;

/// Is it the turn of the mark of `function` in stretch `now`?
fn has_turn(function: &[u8], now: u64) -> bool {
    u64::from(Key::of(&[function]).0[0]) % TURNS == now % TURNS
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs() / TURN.as_secs()
}

impl Store {
    /// Is `id` a mark? It has no code and no signature.
    pub(super) fn is_mark(&self, id: VersionId) -> bool {
        (self.kept.outside(id)).is_none_or(|of| of.signature.is_empty())
    }

    /// The mark of `function` fits: is it gone by?
    pub(super) fn holds(&self, function: &[u8]) -> bool {
        // For tests: every mark has its turn.
        let all = std::env::var_os("VELT_KEPT_RETRY").is_some_and(|v| v == "1");
        let tried = all || has_turn(function, now());
        if tried {
            lock(&self.tried).insert(function.to_vec());
        }
        !tried
    }
}

impl Lowered {
    /// The functions that get a mark: a mark that was passed over and is right still is there.
    pub(super) fn marked(&self) -> impl Iterator<Item = &velt_vir::NeverKept> {
        let tried = std::mem::take(&mut *lock(&self.store.tried));
        (self.out.never.iter()).filter(move |n| !tried.contains(&n.function))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In as many stretches as there are turns each function has one, and few have the same.
    #[test]
    fn every_mark_has_its_turn() {
        let functions: Vec<Vec<u8>> = (0..1000).map(|n| format!("f{n}").into_bytes()).collect();
        for from in [0, 5_000_000] {
            for f in &functions {
                let turns = (from..from + TURNS).filter(|now| has_turn(f, *now));
                assert_eq!(turns.count(), 1);
            }
            let same = functions.iter().filter(|f| has_turn(f, from)).count();
            assert!(same < 100, "{same} at once");
        }
    }
}
