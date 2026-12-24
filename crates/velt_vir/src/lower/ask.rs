//! What is known of the whole program while a function is lowered, behind types that can only be
//! asked (#5249): the counted types and the program-wide flags (boxing/ `Boxing`).
//!
//! The code of a function depends on its body and on the answers it gets here, so code kept from
//! one build may stand for the function in another where it would get the same answers. That
//! needs every question known. So a fact has no reader but these methods: one question, one
//! answer. [`Set::all`] and [`Known::whole`] give all there is of something, which no list of
//! questions covers; a function lowered with them is the program's own.

use std::collections::BTreeSet;
use std::fmt::{Debug, Formatter};
use std::hash::Hash;

use rustc_hash::FxHashSet;

use super::record::{self, Say};

/// One fact of the whole program.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Known<T>(T);

impl<T: Copy + Say> Known<T> {
    #[inline]
    pub(super) fn get(&self) -> T {
        record::asked_field(self, || ().say(), || self.0.say());
        self.0
    }
}

impl<T> Known<T> {
    /// A table of the program, whole (module docs).
    #[track_caller]
    pub(super) fn whole(&self) -> &T {
        record::own("a table of the counted types");
        &self.0
    }

    pub(super) fn set(&mut self, to: T) {
        self.0 = to;
    }
}

impl<K: Eq + Hash + Say, V: Say> Known<rustc_hash::FxHashMap<K, V>> {
    /// What the table has for `k`.
    pub(super) fn of(&self, k: &K) -> Option<&V> {
        let v = self.0.get(k);
        record::asked_field(self, || k.say(), || v.say());
        v
    }
}

/// A flag that only turns on.
impl std::ops::BitOrAssign<bool> for Known<bool> {
    fn bitor_assign(&mut self, on: bool) {
        self.0 |= on;
    }
}

/// A set of types, definitions or names.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Set<T: Eq + Hash>(FxHashSet<T>);

impl<T: Eq + Hash> Set<T> {
    #[inline]
    pub(super) fn contains<Q: Eq + Hash + Say + ?Sized>(&self, t: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
    {
        let yes = self.0.contains(t);
        record::asked_field(self, || t.say(), || yes.say());
        yes
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        let yes = self.0.is_empty();
        record::asked_field(self, || ().say(), || yes.say());
        yes
    }

    /// Every element, in no order (module docs).
    #[track_caller]
    pub(super) fn all(&self) -> std::collections::hash_set::Iter<'_, T> {
        record::own("every element of a set of the counted types");
        self.0.iter()
    }

    pub(super) fn insert(&mut self, t: T) -> bool {
        self.0.insert(t)
    }
}

impl<T: Eq + Hash> Default for Set<T> {
    fn default() -> Self {
        Set(FxHashSet::default())
    }
}

impl<T: Eq + Hash> From<FxHashSet<T>> for Set<T> {
    fn from(set: FxHashSet<T>) -> Self {
        Set(set)
    }
}

impl<T: Eq + Hash> FromIterator<T> for Set<T> {
    fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self {
        Set(i.into_iter().collect())
    }
}

impl<T: Eq + Hash> Extend<T> for Set<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, i: I) {
        self.0.extend(i);
    }
}

/// [`Set`] whose elements have an order.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Sorted<T: Ord>(BTreeSet<T>);

impl<T: Ord> Sorted<T> {
    #[inline]
    pub(super) fn contains<Q: Ord + Say + ?Sized>(&self, t: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
    {
        let yes = self.0.contains(t);
        record::asked_field(self, || t.say(), || yes.say());
        yes
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        let yes = self.0.is_empty();
        record::asked_field(self, || ().say(), || yes.say());
        yes
    }

    /// Every element, in order (module docs).
    #[track_caller]
    pub(super) fn all(&self) -> std::collections::btree_set::Iter<'_, T> {
        record::own("every element of a set of the counted types");
        self.0.iter()
    }

    pub(super) fn insert(&mut self, t: T) -> bool {
        self.0.insert(t)
    }
}

impl<T: Ord> Default for Sorted<T> {
    fn default() -> Self {
        Sorted(BTreeSet::new())
    }
}

impl<T: Ord> FromIterator<T> for Sorted<T> {
    fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self {
        Sorted(i.into_iter().collect())
    }
}

impl<T: Ord> Extend<T> for Sorted<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, i: I) {
        self.0.extend(i);
    }
}

// As what they hold (`Boxing::changes`).
impl<T: Debug> Debug for Known<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: Eq + Hash + Debug> Debug for Set<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: Ord + Debug> Debug for Sorted<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
