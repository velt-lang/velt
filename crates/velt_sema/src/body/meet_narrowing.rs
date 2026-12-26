//! The narrowing of sibling branches and of nested scopes put together.

use super::locals::NarrowState;
use super::narrow::literal_facts::Known;
use super::{Excluded, FnCx};
use crate::hir::LocalId;

impl FnCx<'_, '_> {
    /// After sibling branches that both continue: keep only the facts `other` (the state at the
    /// end of the other branch) still has.
    pub fn meet_narrowing(&mut self, other: &NarrowState) {
        // Wherever `other` recorded it: a branch that assigns a variable narrowed outside it
        // records what the new value is in a scope of its own.
        let non_null = |l: &LocalId| other.iter().any(|s| s.0.contains(l));
        let members = |f: &(LocalId, Vec<u32>)| {
            let mut sets = (other.iter().flat_map(|s| &s.1)).filter(|g| g.0 == f.0);
            // It can be the members every one of them allows.
            sets.next().is_some_and(|first| {
                let rest: Vec<_> = sets.collect();
                (first
                    .1
                    .iter()
                    .filter(|v| rest.iter().all(|g| g.1.contains(v))))
                .all(|v| f.1.contains(v))
            })
        };
        let class = |f: &(LocalId, Known)| other.iter().any(|s| s.2.contains(f));
        let excluded = |f: &(LocalId, Excluded)| other.iter().any(|s| s.3.contains(f));
        for (s, (.., x)) in self.f.scopes.iter_mut().zip(other) {
            // A nothing is ruled out after both branches when each rules it out, by a strict
            // test or by narrowing the local to its value (`NonNull` rules out both).
            let mut kept: Vec<_> = (s.excluded.iter())
                .filter(|f| excluded(f) || (f.1.by_non_null() && non_null(&f.0)))
                .copied()
                .collect();
            for f in x {
                if f.1.by_non_null() && s.narrowed.contains(&f.0) && !kept.contains(f) {
                    kept.push(*f);
                }
            }
            s.excluded = kept;
            s.narrowed.retain(non_null);
            s.members.retain(members);
            s.classes.retain(class);
        }
        self.keep_capture_narrowing();
    }
}

/// The state `st` in the outermost `depth` scopes, with what the inner ones hold in the last.
pub(super) fn folded(mut st: NarrowState, depth: usize) -> NarrowState {
    if depth == 0 || st.len() <= depth {
        return st;
    }
    let inner = st.split_off(depth);
    let last = st.last_mut().expect("ICE: no scope");
    for (n, m, c, x) in inner {
        last.0.extend(n);
        last.1.extend(m);
        last.2.extend(c);
        last.3.extend(x);
    }
    st
}
