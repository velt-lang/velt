//! What a function tells the pass it is lowered in: the facts the counted types are closed over
//! (boxing/ `Facts`), behind types whose every write is noted for record.rs, as ask.rs does for
//! what a function asks. A function that got the same answers tells the same.

use std::cell::Cell;
use std::hash::Hash;
use std::ops::Deref;

use rustc_hash::{FxHashMap, FxHashSet};

use super::keep::Unsay;
use super::record::{so_far, told_field, Said, Say};

/// Facts of one kind: types, pairs of types, names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Notes<T: Eq + Hash>(FxHashSet<T>);

impl<T: Eq + Hash> Notes<T> {
    /// Moves the facts out that `pick` names (boxing/replay.rs: a shared body's, told again per
    /// dictionary).
    pub(super) fn take(&mut self, to: &mut Self, pick: &dyn Fn(&T) -> bool)
    where
        T: Clone,
    {
        let picked: Vec<T> = self.0.iter().filter(|x| pick(x)).cloned().collect();
        for x in picked {
            self.0.remove(&x);
            to.0.insert(x);
        }
    }
}

impl<T: Eq + Hash + Say> Notes<T> {
    pub(super) fn insert(&mut self, t: T) -> bool {
        told_field(self, || t.say());
        self.0.insert(t)
    }

    pub(super) fn extend(&mut self, ts: impl IntoIterator<Item = T>) {
        ts.into_iter().for_each(|t| _ = self.insert(t));
    }
}

impl Notes<String> {
    /// [`Self::insert`] of a name, most often told before.
    pub(super) fn insert_name(&mut self, name: &str) {
        told_field(self, || name.say());
        if !self.0.contains(name) {
            self.0.insert(name.to_string());
        }
    }
}

impl<T: Eq + Hash> Default for Notes<T> {
    fn default() -> Self {
        Notes(FxHashSet::default())
    }
}

/// What the pass was told so far, to close the counted types over. While a function is built that
/// depends on which others were built before: such a function is the program's own.
impl<T: Eq + Hash> Deref for Notes<T> {
    type Target = FxHashSet<T>;
    #[track_caller]
    fn deref(&self) -> &FxHashSet<T> {
        so_far();
        &self.0
    }
}

impl<'a, T: Eq + Hash> IntoIterator for &'a Notes<T> {
    type Item = &'a T;
    type IntoIter = std::collections::hash_set::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Something the program does, once a function does it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Note {
    told: bool,
    /// A function the program wrote told it, not std or glue ([`own_code`]).
    by_own: bool,
}

thread_local! {
    static OWN_CODE: Cell<bool> = const { Cell::new(false) };
}

/// Says whether the function being built from now on is one the program wrote; what was so before.
pub(super) fn own_code(own: bool) -> bool {
    OWN_CODE.replace(own)
}

impl Note {
    pub(super) fn set(&mut self) {
        told_field(self, || ().say());
        self.told = true;
        self.by_own |= OWN_CODE.get();
    }

    /// Did a function the program wrote do it? What std's code and glue do may be there for a seed
    /// alone (boxing/seed.rs); this is not.
    pub(super) fn by_own_code(self) -> bool {
        self.by_own
    }

    /// [`Self::get`] for what changes neither a function's answers nor what it tells.
    pub(super) fn peek(self) -> bool {
        self.told
    }

    /// Was it done, as far as the pass has come (as [`Notes`]' `deref`)?
    #[track_caller]
    pub(super) fn get(self) -> bool {
        so_far();
        self.told
    }
}

/// A fact per key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Table<K: Eq + Hash, V>(FxHashMap<K, V>);

impl<K: Eq + Hash + Say, V: Say> Table<K, V> {
    pub(super) fn insert(&mut self, k: K, v: V) {
        told_field(self, || (&k, &v).say());
        self.0.insert(k, v);
    }
}

impl<K: Eq + Hash, V> Table<K, V> {
    /// As [`Notes::take`].
    pub(super) fn take(&mut self, to: &mut Self, pick: &dyn Fn(&V) -> bool)
    where
        K: Copy,
    {
        let picked: Vec<K> = self
            .0
            .iter()
            .filter(|(_, v)| pick(v))
            .map(|(k, _)| *k)
            .collect();
        for k in picked {
            if let Some(v) = self.0.remove(&k) {
                to.0.insert(k, v);
            }
        }
    }
}

impl<K: Eq + Hash, V> Default for Table<K, V> {
    fn default() -> Self {
        Table(FxHashMap::default())
    }
}

impl<K: Eq + Hash, V> Deref for Table<K, V> {
    type Target = FxHashMap<K, V>;
    #[track_caller]
    fn deref(&self) -> &FxHashMap<K, V> {
        so_far();
        &self.0
    }
}

/// A field of the facts, told what a function told in another context or build (keep/take.rs).
pub(super) trait Tell {
    /// `None` when `of` is no fact of this field.
    fn tell(&mut self, of: &Said) -> Option<()>;
}

impl<T: Eq + Hash + Unsay + Say> Tell for Notes<T> {
    fn tell(&mut self, of: &Said) -> Option<()> {
        self.insert(T::unsay(of)?);
        Some(())
    }
}

impl Tell for Note {
    fn tell(&mut self, _: &Said) -> Option<()> {
        self.set();
        Some(())
    }
}

impl<K: Eq + Hash + Unsay + Say, V: Unsay + Say> Tell for Table<K, V> {
    fn tell(&mut self, of: &Said) -> Option<()> {
        let (k, v) = <(K, V)>::unsay(of)?;
        self.insert(k, v);
        Some(())
    }
}
