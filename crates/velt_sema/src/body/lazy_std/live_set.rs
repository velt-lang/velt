//! The definitions the live walk of a check by units found ([`LiveSet`]): shared, not copied, by
//! the passes that ask for them, and asked "is this one live?" by a bit of its own. Several passes
//! ask it of every function there is.

use std::rc::Rc;

use rustc_hash::FxHashSet;

use crate::hir::DefId;
use crate::units::codec::{Codec, Reader, Writer};

#[derive(Clone, Default)]
pub(crate) struct LiveSet(Rc<Found>);

#[derive(Clone, Default)]
struct Found {
    set: FxHashSet<DefId>,
    /// Bit `d` of them: is definition `d` in `set`?
    bits: Vec<u64>,
}

impl LiveSet {
    pub(crate) fn new(set: FxHashSet<DefId>) -> LiveSet {
        let mut found = Found::default();
        for &d in &set {
            found.note(d);
        }
        found.set = set;
        LiveSet(Rc::new(found))
    }

    #[inline]
    pub(crate) fn contains(&self, d: &DefId) -> bool {
        let is = (self.0.bits.get(d.0 as usize / 64)).is_some_and(|w| w >> (d.0 % 64) & 1 != 0);
        debug_assert_eq!(is, self.0.set.contains(d), "ICE: a live set's bits: {d:?}");
        is
    }

    pub(crate) fn set(&self) -> &FxHashSet<DefId> {
        &self.0.set
    }

    pub(crate) fn len(&self) -> usize {
        self.0.set.len()
    }

    pub(crate) fn extend(&mut self, more: impl IntoIterator<Item = DefId>) {
        let found = Rc::make_mut(&mut self.0);
        for d in more {
            found.note(d);
            found.set.insert(d);
        }
    }
}

impl Found {
    fn note(&mut self, d: DefId) {
        let word = d.0 as usize / 64;
        if word >= self.bits.len() {
            self.bits.resize(word + 1, 0);
        }
        self.bits[word] |= 1 << (d.0 % 64);
    }
}

impl Codec for LiveSet {
    fn enc(&self, w: &mut Writer) {
        self.set().enc(w);
    }

    fn dec(r: &mut Reader) -> Self {
        LiveSet::new(Codec::dec(r))
    }
}

#[cfg(test)]
#[test]
fn a_live_set_has_what_it_was_given() {
    let all = [0u32, 63, 64, 700];
    let mut live = LiveSet::new(all.map(DefId).into_iter().collect());
    let before = live.clone();
    live.extend([DefId(65), DefId(1000)]);
    let has = |l: &LiveSet| -> Vec<u32> { (0..2000).filter(|&d| l.contains(&DefId(d))).collect() };
    assert_eq!(has(&live), [0, 63, 64, 65, 700, 1000]);
    assert_eq!(live.len(), 6);
    assert_eq!(has(&before), all, "a copy handed out stays as it was");
}
