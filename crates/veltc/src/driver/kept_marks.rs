//! The marks of functions that can't be kept (`velt_vir::NeverKept`): a build that finds one lowers
//! the function without recording what it asks. Its reason may be gone meanwhile, by an edit somewhere
//! else, which the mark doesn't tell: so each is passed over once in [`TURNS`] builds that meet
//! marks, and the function is recorded as a new one. That costs a build a small part of the recording
//! the marks save, and no build is wrong with a mark or without.

use velt_build_cache::versions::VersionId;
use velt_build_cache::Key;

use super::kept_fns::{lock, Lowered, Store};

const TURNS: u64 = 23;

/// Is it the turn of the mark of `function` in the `build`-th build?
fn has_turn(function: &[u8], build: u64) -> bool {
    u64::from(Key::of(&[function]).0[0]) % TURNS == build % TURNS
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
        let build = *(self.build).get_or_init(|| self.cache.count_build(&self.scope));
        let tried = all || has_turn(function, build);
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

    /// In as many builds as there are turns each function has one, and few have the same.
    #[test]
    fn every_mark_has_its_turn() {
        let functions: Vec<Vec<u8>> = (0..1000).map(|n| format!("f{n}").into_bytes()).collect();
        for from in [0, 5_000_000] {
            for f in &functions {
                let turns = (from..from + TURNS).filter(|build| has_turn(f, *build));
                assert_eq!(turns.count(), 1);
            }
            let same = functions.iter().filter(|f| has_turn(f, from)).count();
            assert!(same < 100, "{same} at once");
        }
    }
}
