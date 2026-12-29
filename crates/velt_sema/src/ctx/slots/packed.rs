//! The slots of a table read from a unit ([`super`]): a pointer for each, and the values of those
//! that are filled one after another behind them. A program fills a few thousand of std's 22,000, and
//! full-size slots (272 bytes for a definition) scattered those over all of the table's pages, each of
//! which the system clears first (#7066).
//!
//! Slots can have one value in common, which is there once ([`Packed::share`]): the definitions a program
//! doesn't load are all `hir::Def::Absent`.
//!
//! Without `T` in a field's type but as a marker, so that the slots stay covariant in it and a `T` that
//! borrows need not outlive them (as [`super`] says).
//!
//! What keeps the `unsafe` here right:
//! 1. A slot's pointer is null, `common`, or to a value that is this slot's alone: it is set only after the
//!    value was written, so a panic while one is made (`T::clone`, the common value's maker) leaves room
//!    unused and no slot changed.
//! 2. A value stays where it is until it is dropped or moved out: chunks are never grown, only added.
//! 3. Through `&self` a slot goes from empty to filled, once, and nothing refers to an empty one; all else
//!    takes `&mut self` or `self`.
//! 4. `T` has a size (checked when compiled), so two values, and the common one, have two addresses.

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::mem::MaybeUninit;

/// How many bytes of values are allocated at a time, about.
const CHUNK_BYTES: usize = 16 * 1024;

pub(super) struct Packed<T> {
    raw: Raw,
    _owns: PhantomData<T>,
}

/// The parts of a [`Packed`], without its type.
struct Raw {
    /// Each slot's value: null for an empty one, `common` for one that has the common value.
    at: Vec<Cell<*mut ()>>,
    /// The allocations the values are in, each of [`per_chunk`], and how much of the last is used.
    chunks: RefCell<Vec<*mut ()>>,
    used: Cell<usize>,
    /// How many slots are filled.
    filled: Cell<usize>,
    /// The value slots have in common, in an allocation of its own (null: none has yet).
    common: *mut (),
    /// `T::clone`, for a slot that has the common value and is written.
    clone: Option<unsafe fn(*const (), *mut ())>,
    /// [`drop_all`] of the slots' type.
    drop: unsafe fn(&mut Raw),
}

impl Drop for Raw {
    fn drop(&mut self) {
        // SAFETY: `drop` is `drop_all::<T>` for the `T` of these slots.
        unsafe { (self.drop)(self) }
    }
}

fn per_chunk<T>() -> usize {
    (CHUNK_BYTES / size_of::<T>()).max(4)
}

fn allocate<T>(n: usize) -> *mut () {
    Box::into_raw(Box::<[T]>::new_uninit_slice(n)).cast()
}

/// # Safety
///
/// `p` is from `allocate::<T>(n)`, and nothing in it is used after this.
unsafe fn free<T>(p: *mut (), n: usize) {
    // SAFETY: the allocation as it was made; its values are not dropped here.
    drop(unsafe {
        Box::from_raw(std::ptr::slice_from_raw_parts_mut(
            p.cast::<MaybeUninit<T>>(),
            n,
        ))
    });
}

/// Drops every value and frees the allocations.
///
/// # Safety
///
/// `raw` is the parts of a `Packed<T>`, which is used no more.
unsafe fn drop_all<T>(raw: &mut Raw) {
    for p in raw.at.iter().map(Cell::get) {
        if !p.is_null() && p != raw.common {
            // SAFETY: a value of its own slot, dropped once.
            unsafe { std::ptr::drop_in_place(p.cast::<T>()) };
        }
    }
    // SAFETY: as above; each allocation is of the size it was made with.
    unsafe {
        if !raw.common.is_null() {
            std::ptr::drop_in_place(raw.common.cast::<T>());
            free::<T>(raw.common, 1);
        }
        for p in raw.chunks.get_mut().drain(..) {
            free::<T>(p, per_chunk::<T>());
        }
    }
}

/// Writes a copy of the `T` at `from` to `to`.
///
/// # Safety
///
/// `from` is a `T`, and `to` room for one.
unsafe fn clone_to<T: Clone>(from: *const (), to: *mut ()) {
    // SAFETY: the caller's promise.
    unsafe { to.cast::<T>().write((*from.cast::<T>()).clone()) };
}

impl<T> Packed<T> {
    /// `n` empty slots.
    pub(super) fn empty(n: usize) -> Self {
        const { assert!(size_of::<T>() > 0, "slots of a type without a size") };
        Packed {
            raw: Raw {
                at: vec![Cell::new(std::ptr::null_mut()); n],
                chunks: RefCell::default(),
                used: Cell::new(0),
                filled: Cell::new(0),
                common: std::ptr::null_mut(),
                clone: None,
                drop: drop_all::<T>,
            },
            _owns: PhantomData,
        }
    }

    /// Room for one more value.
    fn room(&self) -> *mut T {
        let mut chunks = self.raw.chunks.borrow_mut();
        let used = self.raw.used.get();
        let last = match chunks.last() {
            Some(&p) if used < per_chunk::<T>() => p,
            _ => {
                chunks.push(allocate::<T>(per_chunk::<T>()));
                self.raw.used.set(0);
                chunks[chunks.len() - 1]
            }
        };
        let n = self.raw.used.get();
        self.raw.used.set(n + 1);
        // SAFETY: below the chunk's size.
        unsafe { last.cast::<T>().add(n) }
    }

    /// How many bytes the slots and their values take.
    #[cfg(test)]
    fn bytes(&self) -> usize {
        let chunks = self.raw.chunks.borrow().len() * per_chunk::<T>() * size_of::<T>();
        chunks + self.raw.at.capacity() * size_of::<Cell<*mut ()>>() + size_of::<T>()
    }

    /// Slot `i` (in bounds), when it is filled.
    #[inline]
    pub(super) fn get(&self, i: usize) -> Option<&T> {
        // SAFETY: null or a value, which stays where it is and is only written through `&mut self`.
        unsafe { self.raw.at[i].get().cast::<T>().as_ref() }
    }

    /// Are all slots filled? A walk over the whole table asks first, and most come after one that filled it.
    pub(super) fn all_filled(&self) -> bool {
        self.raw.filled.get() == self.raw.at.len()
    }

    pub(super) fn filled(&self, i: usize) -> bool {
        !self.raw.at[i].get().is_null()
    }

    /// Fill slot `i`, which is empty.
    ///
    /// # Safety
    ///
    /// As `Slots::set`'s: `x` is valid for the type these slots were made with.
    pub(super) unsafe fn fill(&self, i: usize, x: T) {
        debug_assert!(!self.filled(i));
        let p = self.room();
        // SAFETY: room for a value, that nothing refers to yet.
        unsafe { p.write(x) };
        self.raw.at[i].set(p.cast());
        self.raw.filled.set(self.raw.filled.get() + 1);
    }

    /// Slot `i` to write, when it is filled: one with the common value gets its own.
    pub(super) fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        let p = self.raw.at[i].get();
        if !p.is_null() && p == self.raw.common {
            let clone = self.raw.clone.expect("ICE: a common value without a copy");
            let own = self.room();
            // SAFETY: the common value, and room for one.
            unsafe { clone(p, own.cast()) };
            self.raw.at[i].set(own.cast());
        }
        // SAFETY: null or a value of this slot alone, with `&mut self`.
        unsafe { self.raw.at[i].get().cast::<T>().as_mut() }
    }

    pub(super) fn push(&mut self, x: T) {
        let p = self.room();
        // SAFETY: room for a value.
        unsafe { p.write(x) };
        self.raw.at.push(Cell::new(p.cast()));
        *self.raw.filled.get_mut() += 1;
    }

    /// Slot `i` has the common value from now on, `x` for the first (every call gives an equal one).
    ///
    /// # Safety
    ///
    /// As `Slots::set`'s.
    pub(super) unsafe fn share(&mut self, i: usize, x: impl FnOnce() -> T)
    where
        T: Clone,
    {
        if self.raw.common.is_null() {
            let x = x();
            let p = allocate::<T>(1);
            // SAFETY: room for one value.
            unsafe { p.cast::<T>().write(x) };
            self.raw.common = p;
            self.raw.clone = Some(clone_to::<T>);
        }
        let old = self.raw.at[i].replace(self.raw.common);
        *self.raw.filled.get_mut() += usize::from(old.is_null());
        if !old.is_null() && old != self.raw.common {
            // SAFETY: the slot's own value, which nothing points at any more.
            unsafe { std::ptr::drop_in_place(old.cast::<T>()) };
        }
    }

    /// The values that are a slot's own, with its number, to write: not the common one. All are filled.
    pub(super) fn own_mut(&mut self) -> impl Iterator<Item = (usize, &mut T)> {
        let common = self.raw.common;
        self.raw.at.iter().enumerate().filter_map(move |(i, p)| {
            let p = p.get();
            assert!(
                !p.is_null(),
                "ICE: a definition table written with entries not decoded"
            );
            // SAFETY: a value of this slot alone, given out once, with `&mut self`.
            (p != common).then(|| (i, unsafe { &mut *p.cast::<T>() }))
        })
    }

    /// The values that are a slot's own, in the slots' order, and where each slot's is among them
    /// (`none` for one with the common value). All are filled.
    pub(super) fn into_own(self, none: u32) -> (Vec<T>, Vec<u32>) {
        let own = |p: *mut ()| p != self.raw.common;
        let n = self.raw.at.iter().filter(|p| own(p.get())).count();
        let (mut values, mut at) = (Vec::with_capacity(n), Vec::with_capacity(self.raw.at.len()));
        for slot in &self.raw.at {
            assert!(!slot.get().is_null(), "ICE: an empty slot taken");
            if !own(slot.get()) {
                at.push(none);
                continue;
            }
            at.push(values.len() as u32);
            let p = slot.replace(std::ptr::null_mut());
            // SAFETY: the slot's own value, moved out: the slot is empty now and won't drop it.
            values.push(unsafe { p.cast::<T>().read() });
        }
        (values, at)
    }

    /// The values in the slots' order, all of which are filled.
    pub(super) fn into_values(self) -> impl Iterator<Item = T> {
        let n = self.raw.at.len();
        let common = self.raw.common;
        let clone = self.raw.clone;
        (0..n).map(move |i| {
            let p = self.raw.at[i].replace(std::ptr::null_mut());
            assert!(!p.is_null(), "ICE: an empty slot taken");
            if p == common {
                let mut own = MaybeUninit::<T>::uninit();
                let clone = clone.expect("ICE: a common value without a copy");
                // SAFETY: the common value, still there as `self` is; then `own` is a value.
                return unsafe {
                    clone(p, own.as_mut_ptr().cast());
                    own.assume_init()
                };
            }
            // SAFETY: the slot's own value, moved out: the slot is empty now and won't drop it.
            unsafe { p.cast::<T>().read() }
        })
    }
}

impl<T: Clone> Clone for Packed<T> {
    fn clone(&self) -> Self {
        let mut new = Packed::empty(self.raw.at.len());
        for i in 0..self.raw.at.len() {
            let p = self.raw.at[i].get();
            if p.is_null() {
                continue;
            }
            // SAFETY: a value of `self`'s, copied for slots of the same type.
            unsafe {
                let x = &*p.cast::<T>();
                match p == self.raw.common {
                    true => new.share(i, || x.clone()),
                    false => new.fill(i, x.clone()),
                }
            }
        }
        new
    }
}

#[cfg(test)]
#[path = "packed_tests.rs"]
mod tests;
