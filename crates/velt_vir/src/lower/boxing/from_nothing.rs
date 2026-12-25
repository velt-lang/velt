//! Whether the counted types a pass started from are the program's own, whatever they came from: a
//! last build's (seed.rs) may hold types this program gives no reason to count.

use super::Boxing;
use crate::lower::Cx;

impl Cx<'_> {
    /// `counted`, the types this pass had, as the pass's facts alone imply them, from no counted
    /// types. `None`: the program counts others, so another one is built from nothing.
    ///
    /// `interior` may have more (from the last build, or a fact only an earlier pass found) when
    /// no answer of this pass hung on it (`Cx::unique_refs`).
    pub(in crate::lower) fn closed_from_nothing(&mut self, counted: &Boxing) -> Option<Boxing> {
        if counted.locks_may_follow_seed() {
            return None;
        }
        let own = std::mem::replace(&mut self.boxing, Boxing::initial(self.hir));
        let mut closed = self.close_boxing();
        self.boxing = own;
        let interior = std::mem::replace(&mut closed.interior, counted.interior.clone());
        let told = self.interior_told.borrow();
        let same = closed == *counted && told.iter().all(|t| interior.contains(t));
        closed.interior = interior;
        same.then_some(closed)
    }
}
