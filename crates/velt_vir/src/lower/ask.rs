//! What is known of the whole program while a function is lowered, behind types that can only be
//! asked (#5249): the counted types and the program-wide flags (boxing/ `Boxing`).
//!
//! The code of a function depends on its body and on the answers it gets here, so code kept from
//! one build may stand for the function in another where it would get the same answers. That
//! needs every question known. So a fact has no reader but these methods: one question, one
//! answer. [`Set::all`] and [`Known::whole`] give all there is of something, which no list of
//! questions covers, so they ask for leave ([`Overview`]).

use std::collections::BTreeSet;
use std::fmt::{Debug, Formatter};
use std::hash::Hash;

use rustc_hash::FxHashSet;

use super::keep::Unsay;
use super::record::{self, Overview, Said, Say};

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
    pub(super) fn whole(&self, _: Overview<'_>) -> &T {
        &self.0
    }

    pub(super) fn set(&mut self, to: T) {
        self.0 = to;
    }

    /// The answer, not told as one a function asked for: none that is kept follows it.
    pub(super) fn peek(&self) -> &T {
        &self.0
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

    /// Does the set have what `t` gives, which an empty one is not asked for? The question is
    /// about that element alone: that the set is empty holds for the whole program, and a function
    /// that asked it would be another in each program that has something there, whatever its own
    /// types are.
    #[inline]
    pub(super) fn has(&self, t: impl FnOnce() -> T) -> bool
    where
        T: Say,
    {
        (record::on() || !self.0.is_empty()) && self.contains(&t())
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        let yes = self.0.is_empty();
        record::asked_field(self, || ().say(), || yes.say());
        yes
    }

    /// Whether it has `t`, not told as a question of a function: none that is kept follows it.
    pub(super) fn peek(&self, t: &T) -> bool {
        self.0.contains(t)
    }

    /// Every element, in no order (module docs).
    pub(super) fn all(&self, _: Overview<'_>) -> std::collections::hash_set::Iter<'_, T> {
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
    /// Whether it has `t`, not told as a question of a function: none that is kept follows it.
    pub(super) fn peek<Q: Ord + ?Sized>(&self, t: &Q) -> bool
    where
        T: std::borrow::Borrow<Q>,
    {
        self.0.contains(t)
    }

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
    pub(super) fn all(&self, _: Overview<'_>) -> std::collections::btree_set::Iter<'_, T> {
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

/// A field of the counted types, asked again by what record.rs noted (again.rs).
pub(super) trait Field {
    /// Its answer about `of`; `None` when it has none for that.
    fn ask(&self, of: &Said) -> Option<Said>;
}

/// What a [`Known`] answers.
pub(super) trait Fact {
    fn ask(&self, of: &Said) -> Option<Said>;
}

macro_rules! plain_facts {
    ($($t:ty)*) => {$(
        impl Fact for $t {
            fn ask(&self, of: &Said) -> Option<Said> {
                <()>::unsay(of).map(|()| self.say())
            }
        }
    )*};
}
plain_facts! { bool Option<velt_sema::hir::TyId> Option<velt_sema::hir::DefId> }

impl<K: Eq + Hash + Unsay, V: Say> Fact for rustc_hash::FxHashMap<K, V> {
    fn ask(&self, of: &Said) -> Option<Said> {
        Some(self.get(&K::unsay(of)?).say())
    }
}

/// A list is only read whole.
impl<T> Fact for Vec<T> {
    fn ask(&self, _: &Said) -> Option<Said> {
        None
    }
}

impl<T: Fact> Field for Known<T> {
    fn ask(&self, of: &Said) -> Option<Said> {
        self.0.ask(of)
    }
}

/// `has` of the element `of` names, or whether there is `none`.
pub(super) fn ask_set<T: Unsay>(of: &Said, none: bool, has: impl Fn(&T) -> bool) -> Option<Said> {
    match <()>::unsay(of) {
        Some(()) => Some(none.say()),
        None => Some(has(&T::unsay(of)?).say()),
    }
}

impl<T: Eq + Hash + Unsay> Field for Set<T> {
    fn ask(&self, of: &Said) -> Option<Said> {
        ask_set(of, self.0.is_empty(), |t| self.0.contains(t))
    }
}

impl<T: Ord + Unsay> Field for Sorted<T> {
    fn ask(&self, of: &Said) -> Option<Said> {
        ask_set(of, self.0.is_empty(), |t| self.0.contains(t))
    }
}
