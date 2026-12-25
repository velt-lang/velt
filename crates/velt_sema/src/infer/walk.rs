//! The memory of one match of a pattern (`Ctx::match_ty`). A type may name another several
//! times (`type L1 = (a: L0, b: L0) => L0`), and those may do the same: walking every mention
//! took exponential time in the depth (#5657).

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::TyId;

/// The steps of a match before it remembers its pairs: nearly every one ends sooner, and then
/// costs no table.
const PLAIN_STEPS: u32 = 64;

/// The match being run: its slots and the pairs whose answer is known.
#[derive(Clone, Default)]
pub(crate) struct MatchWalk {
    /// The address of the slots being bound. A match with other slots inside it (both alive, so
    /// at two addresses) is a walk of its own. Empty slots may share an address, and there is
    /// nothing to bind in them.
    slots: usize,
    steps: u32,
    /// The answer for a pattern and a type once this many slots are bound, for the walks that
    /// bound none: slots are only ever filled, so with as many of them bound they are the same,
    /// and walking the pair again would do and answer the same.
    pub(crate) known: FxHashMap<(TyId, TyId, usize), bool>,
}

impl Ctx<'_> {
    /// Bind unknown slots in `pat` from `actual`. Returns false on a structural mismatch (the
    /// caller reports mismatches later, after coercions, so the result is advisory).
    pub fn match_ty(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) -> bool {
        let at = slots.as_ptr() as usize;
        if self.match_walk.slots == at {
            return self.match_step(pat, actual, slots);
        }
        let walk = MatchWalk {
            slots: at,
            ..Default::default()
        };
        let outer = std::mem::replace(&mut self.match_walk, walk);
        let ok = self.match_step(pat, actual, slots);
        self.match_walk = outer;
        ok
    }

    /// `matched` of the parts of `pat` and `actual`; true for a pair met again inside itself: two
    /// types that name themselves (`type W = number | ((x: number) => W)` and another such one,
    /// #6357) have no last part, and nothing more to bind.
    pub(super) fn match_inside(
        &mut self,
        pat: TyId,
        actual: TyId,
        matched: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        if self.recursive.matching.contains(&(pat, actual)) {
            return true;
        }
        self.recursive.matching.push((pat, actual));
        let ok = matched(self);
        self.recursive.matching.pop();
        ok
    }

    /// One pair of the running match, from memory where its answer is known.
    fn match_step(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) -> bool {
        crate::check_work::add_match_step();
        self.match_walk.steps += 1;
        if self.match_walk.steps <= PLAIN_STEPS {
            return self.match_pair(pat, actual, slots);
        }
        let bound = |slots: &[Option<TyId>]| slots.iter().flatten().count();
        let key = (pat, actual, bound(slots));
        if let Some(&ok) = self.match_walk.known.get(&key) {
            return ok;
        }
        let ok = self.match_pair(pat, actual, slots);
        if bound(slots) == key.2 {
            self.match_walk.known.insert(key, ok);
        }
        ok
    }
}
