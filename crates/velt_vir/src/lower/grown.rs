//! A table of the lowering kept for `velt dev` (kept.rs) that knows what is new in it: a program has tens of
//! thousands of static tables and layouts, and a save adds a few.

use std::ops::{Deref, Index, IndexMut};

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

    pub(in crate::lower) fn push(&mut self, entry: T) {
        self.all.push(entry);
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

    #[test]
    fn what_is_handed_over_makes_the_table_as_it_is() {
        let mut t = Grown::of(vec![]);
        (0..5).for_each(|n| t.push(n));
        let mut given = t.tell_all();
        t[1] = 10;
        t.push(5);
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
        assert_eq!(t[2] + t.iter().sum::<i32>(), 71);
        let new = t.take_new();
        assert!(new.changed.is_empty() && new.added.is_empty());
        t[5] = 51;
        t[2] = 2;
        assert_eq!(t.take_new().put(&mut given), [5]);
        assert_eq!(given, t.into_all());
    }
}
