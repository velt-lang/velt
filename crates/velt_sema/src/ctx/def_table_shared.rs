//! What copies of a table have in common ([`DefTable::share`]).

use std::rc::Rc;

use super::super::slots::Slots;
use super::{clone_to, DefTable, Layer};

impl<T> DefTable<T> {
    /// Gives what the table holds to all copies made of it from now on, with what it shared already: a copy takes no entry with it,
    /// and has one of its own from its first write.
    pub(crate) fn share(&mut self)
    where
        T: Clone,
    {
        let n = self.items.len();
        let slots = std::mem::replace(&mut self.items, Slots::empty(n)).seal();
        let below = self.under.take();
        self.under = Some(Rc::new(Layer { slots, below }));
        self.clone_entry = Some(clone_to::<T>);
        self.items.note_writes();
    }

    /// [`Self::share`], where most entries written since the last time are what they were, as `same`
    /// tells: a pass that goes over a body to write opens it whether it changes or not. Those are read
    /// from what was shared before again. Not done, and the table as it was, when somebody `waits`.
    pub(crate) fn share_changed(
        &mut self,
        waits: &dyn Fn() -> bool,
        same: impl Fn(&T, &T) -> bool,
    ) -> bool
    where
        T: Clone,
    {
        if self.under.is_some() {
            let n = self.items.len();
            let changed = Slots::empty(n);
            for i in 0..n {
                let Some(x) = self.items.get(i) else { continue };
                if waits() {
                    return false;
                }
                if !self.under(i).is_some_and(|was| same(x, was)) {
                    // SAFETY: a copy of a value that these slots' own table holds.
                    unsafe { changed.set(i, x.clone()) };
                }
            }
            self.items = changed;
        }
        self.share();
        true
    }

    /// How many entries the last [`Self::share`] took out of the table itself.
    #[cfg(test)]
    pub(crate) fn last_shared(&self) -> usize {
        let slots = self.under.as_ref().map(|u| &u.slots);
        slots.map_or(0, |s| (0..s.len()).filter(|&i| s.get(i).is_some()).count())
    }

    /// Entry `i` as it was when the table was shared.
    pub(crate) fn shared(&self, i: usize) -> Option<&T> {
        self.under(i)
    }

    /// How many entries were there when the table was shared: the later ones are its own.
    pub(crate) fn shared_len(&self) -> usize {
        self.under.as_ref().map_or(0, |u| u.slots.len())
    }

    /// The entries written since [`DefTable::share`], each once: what a copy has that the others
    /// don't, but for those pushed. An entry only read is not among them, decoded or not.
    pub(crate) fn wrote(&self) -> (&[u32], usize) {
        (self.items.wrote(), self.items.len())
    }
}
