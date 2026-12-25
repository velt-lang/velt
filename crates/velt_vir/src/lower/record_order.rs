//! What record.rs notes of a function: a list in the order it was noted, each thing once.

use rustc_hash::FxHashSet;

/// What was noted, in the order it was, each once.
#[derive(Clone, Debug)]
pub(super) struct InOrder<T> {
    list: Vec<T>,
    seen: FxHashSet<T>,
}

impl<T> Default for InOrder<T> {
    fn default() -> Self {
        InOrder {
            list: vec![],
            seen: FxHashSet::default(),
        }
    }
}

impl<T: Clone + Eq + std::hash::Hash> InOrder<T> {
    pub(super) fn insert(&mut self, x: T) {
        if self.seen.insert(x.clone()) {
            self.list.push(x);
        }
    }

    pub(super) fn append(&mut self, more: Self) {
        more.list.into_iter().for_each(|x| self.insert(x));
    }

    pub(super) fn len(&self) -> usize {
        self.list.len()
    }

    pub(super) fn iter(&self) -> std::slice::Iter<'_, T> {
        self.list.iter()
    }
}
