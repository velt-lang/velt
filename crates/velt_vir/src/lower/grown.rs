//! The tables whose entries have numbers, and which number a thing has. Only [`Grown::add`] gives one out, so
//! that who gets which is decided in one place.
//!
//! A table also knows what is new in it, for the lowering kept for `velt dev` (kept.rs): a program has tens of
//! thousands of static tables and layouts, and a save adds a few.

use std::borrow::Borrow;
use std::hash::Hash;
use std::ops::{Deref, Index, IndexMut};

use rustc_hash::FxHashMap;

use crate::vir::{AggId, AggLayout, ExternFn, ExternId, StaticData, StaticId};

/// What has a number of its own kind.
pub(in crate::lower) trait Entry {
    type Id: Copy;

    fn id(number: u32) -> Self::Id;
}

impl Entry for StaticData {
    type Id = StaticId;

    fn id(number: u32) -> StaticId {
        StaticId(number)
    }
}

impl Entry for ExternFn {
    type Id = ExternId;

    fn id(number: u32) -> ExternId {
        ExternId(number)
    }
}

impl Entry for AggLayout {
    type Id = AggId;

    fn id(number: u32) -> AggId {
        AggId(number)
    }
}

/// The number of each thing `K` that has one: one entry of a table is made for it, whoever asks.
#[derive(Clone, Debug)]
pub(in crate::lower) struct Made<K, N>(FxHashMap<K, N>);

impl<K, N> Default for Made<K, N> {
    fn default() -> Self {
        Made(FxHashMap::default())
    }
}

impl<K: Eq + Hash, N: Copy> Made<K, N> {
    #[inline]
    pub(in crate::lower) fn get<Q>(&self, of: &Q) -> Option<N>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.0.get(of).copied()
    }

    pub(in crate::lower) fn insert(&mut self, of: K, number: N) {
        self.0.insert(of, number);
    }

    pub(in crate::lower) fn remove(&mut self, of: &K) -> Option<N> {
        self.0.remove(of)
    }

    pub(in crate::lower) fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.0.retain(|of, _| keep(of));
    }

    pub(in crate::lower) fn len(&self) -> usize {
        self.0.len()
    }

    /// In no order.
    pub(in crate::lower) fn iter(&self) -> impl Iterator<Item = (&K, N)> {
        self.0.iter().map(|(of, n)| (of, *n))
    }
}

impl<K: Eq + Hash> Made<K, u32> {
    /// The number of `of`, from 0 in the order they are asked for: there is no table of these.
    pub(in crate::lower) fn count(&mut self, of: K) -> u32 {
        let next = self.0.len() as u32;
        *self.0.entry(of).or_insert(next)
    }
}

/// Entries by number, which are added and changed, never taken out.
#[derive(Clone, Debug)]
pub(in crate::lower) struct Grown<T> {
    all: Vec<T>,
    /// How many there were when they were handed over last ([`Self::take_new`]).
    told: usize,
    /// Which of those may have changed since.
    touched: Vec<u32>,
}

/// What is new in a table since it was handed over last.
pub(in crate::lower) struct New<T> {
    /// How many there were.
    from: usize,
    changed: Vec<(u32, T)>,
    added: Vec<T>,
}

impl<T: Clone> Grown<T> {
    pub(in crate::lower) fn of(all: Vec<T>) -> Grown<T> {
        Grown {
            all,
            told: 0,
            touched: vec![],
        }
    }

    /// All of it, handed over.
    pub(in crate::lower) fn tell_all(&mut self) -> Vec<T> {
        self.told = self.all.len();
        self.touched.clear();
        self.all.clone()
    }

    /// What is new since the last time, handed over.
    pub(in crate::lower) fn take_new(&mut self) -> New<T> {
        let mut touched = std::mem::take(&mut self.touched);
        touched.sort_unstable();
        touched.dedup();
        let from = std::mem::replace(&mut self.told, self.all.len());
        New {
            from,
            changed: (touched.into_iter())
                .map(|i| (i, self.all[i as usize].clone()))
                .collect(),
            added: self.all[from..].to_vec(),
        }
    }

    pub(in crate::lower) fn into_all(self) -> Vec<T> {
        self.all
    }

    pub(in crate::lower) fn all_mut(&mut self) -> &mut [T] {
        self.touched.extend(0..self.told as u32);
        &mut self.all
    }
}

impl<T: Entry> Grown<T> {
    /// Puts `entry` last; its number.
    pub(in crate::lower) fn add(&mut self, entry: T) -> T::Id {
        self.add_own(|_| entry)
    }

    /// [`Self::add`] of an entry that has its own number in it.
    pub(in crate::lower) fn add_own(&mut self, entry: impl FnOnce(T::Id) -> T) -> T::Id {
        let id = T::id(self.all.len() as u32);
        self.all.push(entry(id));
        id
    }
}

impl<T: PartialEq> New<T> {
    /// Does `table` have all that was handed over before?
    pub(in crate::lower) fn fits(&self, table: &[T]) -> bool {
        table.len() >= self.from
    }

    /// Puts it into `table`, which is as it was handed over the last time, but for entries of others after it:
    /// the numbers of what is new. (One written to may hold what it held.)
    pub(in crate::lower) fn put(self, table: &mut Vec<T>) -> Vec<usize> {
        table.truncate(self.from);
        let mut new = vec![];
        for (i, entry) in self.changed {
            let i = i as usize;
            if table[i] != entry {
                table[i] = entry;
                new.push(i);
            }
        }
        table.extend(self.added);
        new.extend(self.from..table.len());
        new
    }
}

impl<T> Deref for Grown<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.all
    }
}

impl<T> Index<usize> for Grown<T> {
    type Output = T;

    fn index(&self, i: usize) -> &T {
        &self.all[i]
    }
}

impl<T> IndexMut<usize> for Grown<T> {
    fn index_mut(&mut self, i: usize) -> &mut T {
        if i < self.told {
            self.touched.push(i as u32);
        }
        &mut self.all[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Entry for u32 {
        type Id = u32;

        fn id(number: u32) -> u32 {
            number
        }
    }

    #[test]
    fn an_entry_gets_the_number_of_its_place() {
        let mut t = Grown::of(vec![7]);
        let numbers = [t.add(5), t.add_own(|own| 10 * own), t.add(6)];
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(*t, [7, 5, 20, 6]);
        let mut made = Made::default();
        made.insert("twenty".to_string(), numbers[1]);
        assert_eq!((made.get("twenty"), made.get("six")), (Some(2), None));
        let mut counted = Made::default();
        assert_eq!(["b", "a", "b", "c"].map(|k| counted.count(k)), [0, 1, 0, 2]);
    }

    #[test]
    fn what_is_handed_over_makes_the_table_as_it_is() {
        let mut t = Grown::of(vec![]);
        (0..5).for_each(|n| _ = t.add(n));
        let mut given = t.tell_all();
        t[1] = 10;
        t.add(5);
        t[5] = 50;
        let new = t.take_new();
        assert_eq!(
            (&new.changed[..], &new.added[..]),
            (&[(1, 10)][..], &[50][..])
        );
        assert!(new.fits(&given) && !new.fits(&given[..4]));
        // (An entry somebody else put after them goes.)
        given.push(99);
        assert_eq!(new.put(&mut given), [1, 5]);
        assert_eq!(given, [0, 10, 2, 3, 4, 50]);
        // Read alone, nothing is new.
        assert_eq!(t[2] + t.iter().sum::<u32>(), 71);
        let new = t.take_new();
        assert!(new.changed.is_empty() && new.added.is_empty());
        t[5] = 51;
        t[2] = 2;
        assert_eq!(t.take_new().put(&mut given), [5]);
        assert_eq!(given, t.into_all());
    }
}
