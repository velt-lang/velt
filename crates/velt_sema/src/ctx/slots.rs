//! A vector whose slots may be empty until first read ([`Slots::set`] through a shared
//! reference), for `DefTable`'s entries decoded on demand. Unlike a `Vec<OnceCell<T>>` it is
//! covariant in `T` (a `DefTable<DefInfo<'m>>` is one for a shorter `'m`, as a `Vec` is): the
//! slots are behind a raw pointer, not an `UnsafeCell`.
//!
//! Sound because a slot is written once, while empty, and no reference to an empty slot is
//! ever made; a filled slot is only read through `&self` and written through `&mut self`. Not
//! `Send` or `Sync` (the raw pointer), like the checker's context that holds it.
//!
//! Covariance is why filling a slot is `unsafe`: through a `Slots<DefInfo<'short>>` that is
//! really a `Slots<DefInfo<'long>>`, a safe `set` could store a value that borrows for `'short`
//! where the owner reads it for `'long`. [`Slots::set`]'s caller promises the value is valid for
//! the type the slots were made with; the one caller is a table's own decoder, whose values
//! borrow the unit's arena, which outlives the table.

use std::cell::Cell;
use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

pub(crate) struct Slots<T> {
    ptr: NonNull<MaybeUninit<T>>,
    len: usize,
    cap: usize,
    /// How many leading slots are filled for sure: `len` when every slot is (no flags, or every
    /// flag set), else 0. A read of a table built in memory, or of one decoded whole, is then
    /// one comparison, as a `Vec`'s bounds check is.
    quick: Cell<usize>,
    /// How many slots are filled (with flags: when it reaches `len`, `quick` does too).
    filled: Cell<usize>,
    /// Frees the slots: a field of a type without `T`, so that, as with a `Vec`, a `T` that
    /// borrows (`DefInfo<'m>`) need not outlive the table (a `Drop` for `Slots<T>` would need
    /// `may_dangle`, which stable Rust doesn't have). Declared before `ready`, which it reads:
    /// fields are dropped in order.
    free: Free,
    /// Whether each slot is filled; empty when every slot is (a table built in memory, as all
    /// but a unit's decoded on demand are: its reads test this vector's length, not a flag).
    ready: Vec<Cell<bool>>,
    /// The slots that were written, each once, while it is there ([`Slots::note_writes`]). Every
    /// way to a slot's value to write ([`Slots::get_mut`], [`Slots::put`], [`Slots::all_mut`])
    /// notes it; a slot filled on first read ([`Slots::set`]) is no write.
    wrote: Option<Box<Wrote>>,
    _owns: PhantomData<T>,
}

/// Which slots were written ([`Slots::note_writes`]).
#[derive(Clone, Default)]
struct Wrote {
    list: Vec<u32>,
    /// Whether each slot is in the list; those past its end are not.
    seen: Vec<bool>,
}

impl Wrote {
    fn note(&mut self, i: usize) {
        if self.seen.len() <= i {
            self.seen.resize(i + 1, false);
        }
        if !std::mem::replace(&mut self.seen[i], true) {
            self.list.push(i as u32);
        }
    }
}

/// Drops the filled slots of a [`Slots`] and frees its allocation.
struct Free {
    ptr: *mut u8,
    cap: usize,
    /// The table's `len` and `ready` (`None`: every slot is filled), kept by the table itself
    /// ([`Slots::sync`]).
    len: usize,
    ready: Option<*const Cell<bool>>,
    drop: unsafe fn(*mut u8, usize, usize, Option<*const Cell<bool>>),
}

impl Drop for Free {
    fn drop(&mut self) {
        // SAFETY: `drop` is `drop_slots::<T>` for the table's `T`, over its own parts.
        unsafe { (self.drop)(self.ptr, self.len, self.cap, self.ready) }
    }
}

/// Drop the filled ones of `len` slots of `T` at `ptr` (`ready` says which; `None`: all), then
/// free the allocation of `cap`.
unsafe fn drop_slots<T>(ptr: *mut u8, len: usize, cap: usize, ready: Option<*const Cell<bool>>) {
    let ptr = ptr.cast::<MaybeUninit<T>>();
    for i in 0..len {
        // SAFETY: the caller's parts: `ready` has `len` flags, and a filled slot is initialized.
        unsafe {
            if ready.is_none_or(|r| (*r.add(i)).get()) {
                (*ptr.add(i)).assume_init_drop();
            }
        }
    }
    // SAFETY: the allocation's own parts (its slots are dropped above).
    drop(unsafe { Vec::from_raw_parts(ptr, 0, cap) });
}

impl<T> Slots<T> {
    fn from_vec(v: Vec<MaybeUninit<T>>, ready: Vec<Cell<bool>>) -> Self {
        let mut v = std::mem::ManuallyDrop::new(v);
        let (len, cap) = (v.len(), v.capacity());
        let ptr = NonNull::new(v.as_mut_ptr()).unwrap_or(NonNull::dangling());
        debug_assert!(ready.is_empty() || ready.len() == len);
        let free = Free {
            ptr: ptr.as_ptr().cast(),
            cap,
            len,
            ready: (!ready.is_empty()).then_some(ready.as_ptr()),
            drop: drop_slots::<T>,
        };
        Slots {
            ptr,
            len,
            cap,
            quick: Cell::new(if ready.iter().all(Cell::get) { len } else { 0 }),
            filled: Cell::new(match ready.is_empty() {
                true => len,
                false => ready.iter().filter(|r| r.get()).count(),
            }),
            ready,
            free,
            wrote: None,
            _owns: PhantomData,
        }
    }

    /// Point [`Free`] at the parts as they are now.
    fn sync(&mut self) {
        self.free.ptr = self.ptr.as_ptr().cast();
        self.free.cap = self.cap;
        self.free.len = self.len;
        self.free.ready = (!self.ready.is_empty()).then_some(self.ready.as_ptr());
    }

    /// `n` empty slots.
    pub(crate) fn empty(n: usize) -> Self {
        let mut v = Vec::with_capacity(n);
        // SAFETY: a `MaybeUninit` needs no initialization (and no page of it is touched here).
        unsafe { v.set_len(n) };
        Slots::from_vec(v, (0..n).map(|_| Cell::new(false)).collect())
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Is every slot filled?
    #[inline]
    pub(crate) fn full(&self) -> bool {
        self.ready.is_empty()
    }

    /// Is slot `i` (in bounds) filled?
    #[inline]
    fn filled(&self, i: usize) -> bool {
        self.ready.is_empty() || self.ready[i].get()
    }

    /// Slot `i`, when it is filled (panics past the end).
    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<&T> {
        if i < self.quick.get() {
            // SAFETY: in bounds (`quick <= len`), and the slots below `quick` are filled.
            return Some(unsafe { (*self.ptr.as_ptr().add(i)).assume_init_ref() });
        }
        self.get_flagged(i)
    }

    /// [`Slots::get`] of a slot past `quick`: out of bounds, or one with a flag.
    fn get_flagged(&self, i: usize) -> Option<&T> {
        assert!(i < self.len, "ICE: definition {i} past the table's end");
        // SAFETY: in bounds; a filled slot is initialized and only written through `&mut self`.
        self.filled(i)
            .then(|| unsafe { (*self.ptr.as_ptr().add(i)).assume_init_ref() })
    }

    /// Fill empty slot `i` (a filled one is left as it is).
    ///
    /// # Safety
    ///
    /// `x` is valid for the type these slots were made with, which may outlive the `T` this call
    /// sees (the slots are covariant: module docs). A table's own decoder makes such values.
    pub(crate) unsafe fn set(&self, i: usize, x: T) {
        assert!(i < self.len, "ICE: definition {i} past the table's end");
        if self.filled(i) {
            return;
        }
        // SAFETY: in bounds, and nothing refers to an empty slot; the pointer is the
        // allocation's own (not derived from a shared reference).
        unsafe { self.ptr.as_ptr().add(i).write(MaybeUninit::new(x)) };
        self.ready[i].set(true);
        self.filled.set(self.filled.get() + 1);
        if self.filled.get() == self.len {
            self.quick.set(self.len);
        }
    }

    /// From now on the slots written are listed ([`Slots::wrote`]).
    pub(crate) fn note_writes(&mut self) {
        self.wrote = Some(Box::default());
    }

    /// The slots written since [`Slots::note_writes`], each once; the pushed ones are not in it.
    pub(crate) fn wrote(&self) -> &[u32] {
        self.wrote.as_ref().map_or(&[], |w| &w.list)
    }

    /// Writes `x` to slot `i`, filled or not.
    ///
    /// # Safety
    ///
    /// As [`Slots::set`]'s: `x` is valid for the type these slots were made with.
    pub(crate) unsafe fn put(&mut self, i: usize, x: T) {
        match self.get_mut(i) {
            Some(slot) => *slot = x,
            None => {
                // SAFETY: the caller's promise.
                unsafe { self.set(i, x) };
                if let Some(w) = &mut self.wrote {
                    w.note(i);
                }
            }
        }
    }

    /// Slot `i` to write, when it is filled.
    pub(crate) fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        assert!(i < self.len, "ICE: definition {i} past the table's end");
        if self.wrote.is_some() && self.filled(i) {
            if let Some(w) = &mut self.wrote {
                w.note(i);
            }
        }
        // SAFETY: as in `get`, with `&mut self`.
        self.filled(i)
            .then(|| unsafe { (*self.ptr.as_ptr().add(i)).assume_init_mut() })
    }

    pub(crate) fn push(&mut self, x: T) {
        // SAFETY: the parts are this vector's own; it is taken apart again at once.
        let mut v = std::mem::ManuallyDrop::new(unsafe {
            Vec::from_raw_parts(self.ptr.as_ptr(), self.len, self.cap)
        });
        v.push(MaybeUninit::new(x));
        self.ptr = NonNull::new(v.as_mut_ptr()).unwrap_or(NonNull::dangling());
        (self.len, self.cap) = (v.len(), v.capacity());
        // The new slot is filled: with flags, it gets one; without, every slot still is.
        if !self.ready.is_empty() {
            self.ready.push(Cell::new(true));
        }
        self.filled.set(self.filled.get() + 1);
        if self.filled.get() == self.len {
            self.quick.set(self.len);
        }
        self.sync();
    }

    /// Moves every filled slot of `over` (as long as this or longer) here; those past the end are
    /// added.
    pub(crate) fn take_over(&mut self, over: Slots<T>) {
        let me = std::mem::ManuallyDrop::new(over);
        for i in 0..me.len {
            if !me.filled(i) {
                continue;
            }
            // SAFETY: a filled slot, read once: `me` drops none of them.
            let x = unsafe { (*me.ptr.as_ptr().add(i)).assume_init_read() };
            if i >= self.len {
                self.push(x);
            } else {
                // SAFETY: a value of a table made for the same type.
                unsafe { self.put(i, x) };
            }
        }
        // SAFETY: the allocation's own parts, whose slots are moved out; the flags are `me`'s own.
        drop(unsafe { Vec::from_raw_parts(me.ptr.as_ptr(), 0, me.cap) });
        // SAFETY: `me` is not dropped, so its flags and its list are freed here alone.
        drop(unsafe { (std::ptr::read(&me.ready), std::ptr::read(&me.wrote)) });
    }

    /// Every slot to write, when all are filled (panics otherwise).
    pub(crate) fn all_mut(&mut self) -> &mut [T] {
        assert!(
            self.ready.iter().all(Cell::get),
            "ICE: a definition table written whole with entries not decoded"
        );
        if let Some(w) = &mut self.wrote {
            (0..self.len).for_each(|i| w.note(i));
        }
        // SAFETY: every slot is initialized, `MaybeUninit<T>` has `T`'s layout, and `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().cast::<T>(), self.len) }
    }

    /// Every slot's value, when all are filled (panics otherwise).
    pub(crate) fn into_vec(self) -> Vec<T> {
        assert!(
            self.ready.iter().all(Cell::get),
            "ICE: a definition table taken with entries not decoded"
        );
        let (ptr, len, cap) = (self.ptr.as_ptr(), self.len, self.cap);
        let mut me = std::mem::ManuallyDrop::new(self);
        // The flags and the list are freed here; the slots go to the vector.
        drop((std::mem::take(&mut me.ready), me.wrote.take()));
        // SAFETY: every slot is initialized, and `MaybeUninit<T>` has `T`'s layout.
        unsafe { Vec::from_raw_parts(ptr.cast::<T>(), len, cap) }
    }
}

impl<T: Clone> Clone for Slots<T> {
    fn clone(&self) -> Self {
        let mut v = Vec::with_capacity(self.len);
        for i in 0..self.len {
            v.push(match self.get(i) {
                Some(x) => MaybeUninit::new(x.clone()),
                None => MaybeUninit::uninit(),
            });
        }
        let mut s = Slots::from_vec(v, self.ready.clone());
        s.wrote = self.wrote.clone();
        s
    }
}

impl<T> FromIterator<T> for Slots<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let v: Vec<MaybeUninit<T>> = iter.into_iter().map(MaybeUninit::new).collect();
        Slots::from_vec(v, vec![])
    }
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Slots::empty(0)
    }
}

#[cfg(test)]
mod tests {
    use super::Slots;

    #[test]
    fn slots_fill_once_and_drop_only_what_was_filled() {
        let s: Slots<String> = Slots::empty(3);
        assert!(s.get(1).is_none());
        // SAFETY: an owned `String` is valid for the slots' type.
        unsafe { s.set(1, "b".into()) };
        // SAFETY: an owned `String` is valid for the slots' type.
        unsafe { s.set(1, "ignored".into()) };
        assert_eq!(s.get(1).map(String::as_str), Some("b"));
        let mut t = s.clone();
        t.push("d".into());
        assert_eq!(t.len(), 4);
        assert_eq!(t.get(3).map(String::as_str), Some("d"));
        *t.get_mut(1).unwrap() = "B".into();
        assert_eq!(s.get(1).map(String::as_str), Some("b"));
        // SAFETY: an owned `String` is valid for the slots' type.
        unsafe { t.set(0, "a".into()) };
        // SAFETY: an owned `String` is valid for the slots' type.
        unsafe { t.set(2, "c".into()) };
        assert_eq!(t.into_vec(), ["a", "B", "c", "d"]);
    }

    #[test]
    fn slots_made_filled_keep_no_flags() {
        let mut s: Slots<String> = ["a", "b"].into_iter().map(String::from).collect();
        assert!(s.full());
        // SAFETY: an owned `String` is valid for the slots' type.
        unsafe { s.set(0, "ignored".into()) };
        s.push("c".into());
        assert!(s.full(), "a pushed slot is filled");
        *s.get_mut(1).unwrap() = "B".into();
        let t = s.clone();
        assert!(t.full());
        assert_eq!(t.get(2).map(String::as_str), Some("c"));
        drop(s);
        assert_eq!(t.into_vec(), ["a", "B", "c"]);
        // No slots at all: filled, and still so as it grows.
        let mut e: Slots<String> = Slots::empty(0);
        e.push("x".into());
        assert!(e.full());
        assert_eq!(e.into_vec(), ["x"]);
        // Slots made empty have flags, also for the ones pushed later.
        let mut l: Slots<String> = Slots::empty(1);
        l.push("y".into());
        assert!(!l.full());
        assert!(l.get(0).is_none());
        assert_eq!(l.get(1).map(String::as_str), Some("y"));
    }

    #[test]
    fn slots_taken_over_are_moved_once() {
        let mut base: Slots<std::rc::Rc<str>> = ["a", "b"].into_iter().map(Into::into).collect();
        let mut over: Slots<std::rc::Rc<str>> = Slots::empty(2);
        let b: std::rc::Rc<str> = "B".into();
        // SAFETY: an owned value of the slots' type.
        unsafe { over.set(1, b.clone()) };
        over.push("c".into());
        base.take_over(over);
        assert_eq!(
            std::rc::Rc::strong_count(&b),
            2,
            "moved, not copied or dropped"
        );
        assert_eq!(base.len(), 3);
        assert_eq!(
            (0..3).map(|i| &**base.get(i).unwrap()).collect::<String>(),
            "aBc"
        );
        drop(base);
        assert_eq!(std::rc::Rc::strong_count(&b), 1);
    }
}
