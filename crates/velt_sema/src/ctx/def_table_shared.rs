//! What copies of a table have in common ([`DefTable::share`]).

use std::rc::Rc;

use super::super::slots::Slots;
use super::{clone_to, Away, DefTable, Layer, Written};
use crate::units::codec::Codec;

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
        self.under = Some(Rc::new(Layer {
            slots,
            below,
            away: None,
        }));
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

    /// A copy that has the entries written out ([`Self::put_away`]), as after [`Self::share`]: they are not
    /// copied first.
    pub(crate) fn written_out(&self) -> Self
    where
        T: Codec + Clone + 'static,
    {
        let n = self.items.len();
        let away = Away::of(n, |i| self.items.get(i), &|| false);
        let away = away.expect("ICE: nobody waits");
        let slots = Slots::empty(n);
        for i in (0..n).filter(|&i| !away.has(i)) {
            if let Some(x) = self.items.get(i) {
                // SAFETY: a copy of a value that these slots' own table holds.
                unsafe { slots.set(i, x.clone()) };
            }
        }
        let mut items = Slots::empty(n);
        items.note_writes();
        DefTable {
            items,
            lazy: self.lazy.clone(),
            frozen_below: self.frozen_below,
            thawed: self.thawed.clone(),
            kept: self.kept.clone(),
            under: Some(Rc::new(Layer {
                slots: slots.seal(),
                below: self.under.clone(),
                away: Some(Written {
                    away,
                    read: Away::read::<T>,
                }),
            })),
            clone_entry: Some(clone_to::<T>),
            #[cfg(debug_assertions)]
            lent: Default::default(),
        }
    }

    /// Has the table entries it shares with its copies?
    pub(crate) fn is_shared(&self) -> bool {
        self.under.is_some()
    }

    /// Writes out what the copies share, for the memory it takes, and forgets what was read of it since it
    /// was. An entry is read back when it is asked for, and stays until the next time. Not done when
    /// somebody `waits`.
    ///
    /// # Safety
    ///
    /// Nothing refers to an entry of this table or of a copy of it, nor holds one lent
    /// ([`DefTable::lend`]), and no other thread uses one now.
    pub(crate) unsafe fn put_away(&self, waits: &dyn Fn() -> bool)
    where
        T: Codec + Clone + 'static,
    {
        let Some(layer) = &self.under else {
            return;
        };
        let n = layer.slots.len();
        let away = match &layer.away {
            Some(_) => None,
            None => match Away::of(n, |i| layer.slots.get(i), waits) {
                Some(away) => Some(away),
                None => return,
            },
        };
        // What doesn't read back stays.
        let slots = Slots::empty(n);
        let is_away =
            |i| (away.as_ref().or(layer.away.as_ref().map(|w| &w.away))).is_some_and(|a| a.has(i));
        for i in (0..n).filter(|&i| !is_away(i)) {
            if let Some(x) = layer.slots.get(i) {
                // SAFETY: a copy of a value that these slots' own table holds.
                unsafe { slots.set(i, x.clone()) };
            }
        }
        let layer = Rc::as_ptr(layer).cast_mut();
        // SAFETY: the caller's promise: the copies' `Rc`s are there, but nobody reads through one now
        // (as `Rc::get_mut_unchecked` asks).
        unsafe {
            (*layer).slots = slots.seal();
            if let Some(away) = away {
                (*layer).away = Some(Written {
                    away,
                    read: Away::read::<T>,
                });
            }
        }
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
