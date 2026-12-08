//! A vector whose slots may be empty until first read ([`Slots::set`] through a shared
//! reference), for `DefTable`'s entries decoded on demand. Unlike a `Vec<OnceCell<T>>` it is
//! covariant in `T` (a `DefTable<DefInfo<'m>>` is one for a shorter `'m`, as a `Vec` is): the
//! slots are behind a raw pointer, not an `UnsafeCell`.
//!
//! Sound because a slot is written once, while empty, and no reference to an empty slot is
//! ever made; a filled slot is only read through `&self` and written through `&mut self`. The
//! slots can be read from several threads (the checker's passes that run on threads, `crate::par`):
//! filling one through `&self` holds a lock, so a slot is written once, and its flag is set with
//! `Release` after the write and read with `Acquire` before a read of the slot.
//!
//! Covariance is why filling a slot is `unsafe`: through a `Slots<DefInfo<'short>>` that is
//! really a `Slots<DefInfo<'long>>`, a safe `set` could store a value that borrows for `'short`
//! where the owner reads it for `'long`. [`Slots::set`]'s caller promises the value is valid for
//! the type the slots were made with; the one caller is a table's own decoder, whose values
//! borrow the unit's arena, which outlives the table.

use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

pub(crate) struct Slots<T> {
    ptr: NonNull<MaybeUninit<T>>,
    len: usize,
    cap: usize,
    /// How many leading slots are filled for sure: `len` when every slot is (no flags, or every
    /// flag set), else 0. A read of a table built in memory, or of one decoded whole, is then
    /// one comparison, as a `Vec`'s bounds check is.
    quick: AtomicUsize,
    /// How many slots are filled (with flags: when it reaches `len`, `quick` does too).
    filled: AtomicUsize,
    /// Held while a slot is filled through `&self`: one writer at a time, and a slot written
    /// once whichever thread fills it.
    fill: Mutex<()>,
    /// Frees the slots: a field of a type without `T`, so that, as with a `Vec`, a `T` that
    /// borrows (`DefInfo<'m>`) need not outlive the table (a `Drop` for `Slots<T>` would need
    /// `may_dangle`, which stable Rust doesn't have). Declared before `ready`, which it reads:
    /// fields are dropped in order.
    free: Free,
    /// Whether each slot is filled; empty when every slot is (a table built in memory, as all
    /// but a unit's decoded on demand are: its reads test this vector's length, not a flag).
    ready: Vec<AtomicBool>,
    _owns: PhantomData<T>,
}

// SAFETY: the slots are owned values of `T` behind the allocation's pointer, as a `Vec<T>`'s are;
// filling one through `&self` is serialized (`fill`) and published by its flag (module docs).
unsafe impl<T: Send> Send for Slots<T> {}
// SAFETY: as for `Send`; a shared `Slots` gives out `&T` (so `T: Sync`) and may be filled with
// a `T` made on another thread (so `T: Send`).
unsafe impl<T: Send + Sync> Sync for Slots<T> {}

/// Drops the filled slots of a [`Slots`] and frees its allocation.
struct Free {
    ptr: *mut u8,
    cap: usize,
    /// The table's `len` and `ready` (`None`: every slot is filled), kept by the table itself
    /// ([`Slots::sync`]).
    len: usize,
    ready: Option<*const AtomicBool>,
    drop: unsafe fn(*mut u8, usize, usize, Option<*const AtomicBool>),
}

// SAFETY: the parts of the `Slots` that holds it, which is `Send` and `Sync` only for a `T` that
// is; `Free` is used only to drop them.
unsafe impl Send for Free {}
// SAFETY: as for `Send`.
unsafe impl Sync for Free {}

impl Drop for Free {
    fn drop(&mut self) {
        // SAFETY: `drop` is `drop_slots::<T>` for the table's `T`, over its own parts.
        unsafe { (self.drop)(self.ptr, self.len, self.cap, self.ready) }
    }
}

/// Drop the filled ones of `len` slots of `T` at `ptr` (`ready` says which; `None`: all), then
/// free the allocation of `cap`.
unsafe fn drop_slots<T>(ptr: *mut u8, len: usize, cap: usize, ready: Option<*const AtomicBool>) {
    let ptr = ptr.cast::<MaybeUninit<T>>();
    for i in 0..len {
        // SAFETY: the caller's parts: `ready` has `len` flags, and a filled slot is initialized.
        unsafe {
            if ready.is_none_or(|r| (*r.add(i)).load(Ordering::Acquire)) {
                (*ptr.add(i)).assume_init_drop();
            }
        }
    }
    // SAFETY: the allocation's own parts (its slots are dropped above).
    drop(unsafe { Vec::from_raw_parts(ptr, 0, cap) });
}

impl<T> Slots<T> {
    fn from_vec(v: Vec<MaybeUninit<T>>, ready: Vec<AtomicBool>) -> Self {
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
            quick: AtomicUsize::new(if ready.iter().all(flag) { len } else { 0 }),
            filled: AtomicUsize::new(match ready.is_empty() {
                true => len,
                false => ready.iter().filter(|r| flag(r)).count(),
            }),
            fill: Mutex::new(()),
            ready,
            free,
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
        let v = (0..n).map(|_| MaybeUninit::uninit()).collect();
        Slots::from_vec(v, (0..n).map(|_| AtomicBool::new(false)).collect())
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
        self.ready.is_empty() || self.ready[i].load(Ordering::Acquire)
    }

    /// Slot `i`, when it is filled (panics past the end).
    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<&T> {
        if i < self.quick.load(Ordering::Acquire) {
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
        // A thread that panicked while filling left no slot half written: the write is one move.
        let _one_writer = self.fill.lock().unwrap_or_else(|e| e.into_inner());
        if self.filled(i) {
            return;
        }
        // SAFETY: in bounds, and nothing refers to an empty slot (its flag is not set, and only
        // the holder of `fill` writes one); the pointer is the allocation's own (not derived
        // from a shared reference).
        unsafe { self.ptr.as_ptr().add(i).write(MaybeUninit::new(x)) };
        self.ready[i].store(true, Ordering::Release);
        let filled = self.filled.fetch_add(1, Ordering::Relaxed) + 1;
        if filled == self.len {
            self.quick.store(self.len, Ordering::Release);
        }
    }

    /// Slot `i` to write, when it is filled.
    pub(crate) fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        assert!(i < self.len, "ICE: definition {i} past the table's end");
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
            self.ready.push(AtomicBool::new(true));
        }
        let filled = *self.filled.get_mut() + 1;
        *self.filled.get_mut() = filled;
        if filled == self.len {
            *self.quick.get_mut() = self.len;
        }
        self.sync();
    }

    /// Every slot to write, when all are filled (panics otherwise).
    pub(crate) fn all_mut(&mut self) -> &mut [T] {
        assert!(
            self.ready.iter().all(flag),
            "ICE: a definition table written whole with entries not decoded"
        );
        // SAFETY: every slot is initialized, `MaybeUninit<T>` has `T`'s layout, and `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().cast::<T>(), self.len) }
    }

    /// Every slot's value, when all are filled (panics otherwise).
    pub(crate) fn into_vec(self) -> Vec<T> {
        assert!(
            self.ready.iter().all(flag),
            "ICE: a definition table taken with entries not decoded"
        );
        let (ptr, len, cap) = (self.ptr.as_ptr(), self.len, self.cap);
        let mut me = std::mem::ManuallyDrop::new(self);
        // The flags are freed here; the slots go to the vector.
        drop(std::mem::take(&mut me.ready));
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
        let ready = self
            .ready
            .iter()
            .map(|r| AtomicBool::new(flag(r)))
            .collect();
        Slots::from_vec(v, ready)
    }
}

/// A slot's flag, as a read of the slot needs it.
fn flag(r: &AtomicBool) -> bool {
    r.load(Ordering::Acquire)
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

    /// Threads filling the same slots: each slot is written once, by one of them, and every
    /// thread then reads what was written.
    #[test]
    fn slots_filled_by_several_threads_are_written_once() {
        let s: Slots<String> = Slots::empty(500);
        std::thread::scope(|scope| {
            for t in 0..4 {
                let s = &s;
                scope.spawn(move || {
                    for i in 0..500 {
                        // SAFETY: an owned `String` is valid for the slots' type.
                        unsafe { s.set(i, format!("{i}:{t}")) };
                        let got = s.get(i).expect("filled");
                        assert!(got.starts_with(&format!("{i}:")), "{got}");
                    }
                });
            }
        });
        let all = s.into_vec();
        assert_eq!(all.len(), 500);
        assert!(all
            .iter()
            .enumerate()
            .all(|(i, v)| v.starts_with(&format!("{i}:"))));
    }
}
