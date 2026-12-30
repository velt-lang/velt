//! A vector whose slots may be empty until first read ([`Slots::set`] through a shared
//! reference), for `DefTable`'s entries decoded on demand. Unlike a `Vec<OnceCell<T>>` it is
//! covariant in `T` (a `DefTable<DefInfo<'m>>` is one for a shorter `'m`, as a `Vec` is): the
//! slots are behind a raw pointer, not an `UnsafeCell`.
//!
//! A table built in memory has its values one after another, as a `Vec` has; one made empty, a unit's,
//! has a pointer for each and packs those that are filled ([`packed`]).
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

use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

use packed::Packed;

mod packed;

pub(crate) struct Slots<T> {
    /// The values of a table built in memory; none with `packed`.
    ptr: NonNull<MaybeUninit<T>>,
    len: usize,
    cap: usize,
    /// How many leading slots are in `ptr`: `len`, or 0 with `packed`. A read of a table built in
    /// memory is then one comparison, as a `Vec`'s bounds check is.
    quick: usize,
    /// Frees the slots: a field of a type without `T`, so that, as with a `Vec`, a `T` that
    /// borrows (`DefInfo<'m>`) need not outlive the table (a `Drop` for `Slots<T>` would need
    /// `may_dangle`, which stable Rust doesn't have).
    free: Free,
    /// The slots of a table made empty.
    packed: Option<Packed<T>>,
    /// The slots that were written, each once, while it is there ([`Slots::note_writes`]). Every
    /// way to a slot's value to write ([`Slots::get_mut`], [`Slots::put`], [`Slots::all_mut`])
    /// notes it; a slot filled on first read ([`Slots::set`]) is no write.
    wrote: Option<Box<Wrote>>,
    /// Shared by copies of a table ([`Slots::seal`]): no slot of it is written or filled any more.
    sealed: bool,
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

/// Drops the values of a [`Slots`] and frees its allocation.
struct Free {
    ptr: *mut u8,
    cap: usize,
    /// The table's `len`, kept by the table itself ([`Slots::sync`]).
    len: usize,
    drop: unsafe fn(*mut u8, usize, usize),
}

impl Drop for Free {
    fn drop(&mut self) {
        // SAFETY: `drop` is `drop_slots::<T>` for the table's `T`, over its own parts.
        unsafe { (self.drop)(self.ptr, self.len, self.cap) }
    }
}

/// Drops the `len` values of type `T` at `ptr`, then frees the allocation of `cap`.
unsafe fn drop_slots<T>(ptr: *mut u8, len: usize, cap: usize) {
    // SAFETY: the caller's parts, each a value: a vector's own.
    drop(unsafe { Vec::from_raw_parts(ptr.cast::<T>(), len, cap) });
}

impl<T> Slots<T> {
    fn from_vec(v: Vec<T>) -> Self {
        let mut v = std::mem::ManuallyDrop::new(v);
        let (len, cap) = (v.len(), v.capacity());
        let ptr =
            NonNull::new(v.as_mut_ptr().cast::<MaybeUninit<T>>()).unwrap_or(NonNull::dangling());
        let free = Free {
            ptr: ptr.as_ptr().cast(),
            cap,
            len,
            drop: drop_slots::<T>,
        };
        Slots {
            ptr,
            len,
            cap,
            quick: len,
            free,
            packed: None,
            wrote: None,
            sealed: false,
            _owns: PhantomData,
        }
    }

    /// Point [`Free`] at the values as they are now.
    fn sync(&mut self) {
        self.free.ptr = self.ptr.as_ptr().cast();
        self.free.cap = self.cap;
        self.free.len = self.quick;
    }

    /// `n` empty slots.
    pub(crate) fn empty(n: usize) -> Self {
        let mut s = Slots::from_vec(vec![]);
        if n > 0 {
            s.len = n;
            s.packed = Some(Packed::empty(n));
        }
        s
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Is this a table built in memory, whose slots are all filled?
    #[inline]
    pub(crate) fn full(&self) -> bool {
        self.packed.is_none()
    }

    /// Is slot `i` (in bounds) filled?
    #[inline]
    fn filled(&self, i: usize) -> bool {
        self.packed.as_ref().is_none_or(|p| p.filled(i))
    }

    /// Slot `i`, when it is filled (panics past the end).
    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<&T> {
        if i < self.quick {
            // SAFETY: in bounds, and every slot in `ptr` is filled.
            return Some(unsafe { (*self.ptr.as_ptr().add(i)).assume_init_ref() });
        }
        self.get_packed(i)
    }

    /// [`Slots::get`] of a slot past `quick`: out of bounds, or a unit's.
    #[inline]
    fn get_packed(&self, i: usize) -> Option<&T> {
        match &self.packed {
            Some(p) if i < self.len => p.get(i),
            _ => panic!("ICE: definition {i} past the table's end"),
        }
    }

    /// Fill empty slot `i` (a filled one is left as it is).
    ///
    /// # Safety
    ///
    /// `x` is valid for the type these slots were made with, which may outlive the `T` this call
    /// sees (the slots are covariant: module docs). A table's own decoder makes such values.
    pub(crate) unsafe fn set(&self, i: usize, x: T) {
        assert!(i < self.len, "ICE: definition {i} past the table's end");
        assert!(
            !self.sealed,
            "ICE: definition {i} written where copies share it"
        );
        match &self.packed {
            // SAFETY: the caller's promise; the slot is empty.
            Some(p) if !p.filled(i) => unsafe { p.fill(i, x) },
            _ => {}
        }
    }

    /// Fills empty slot `i` of shared slots with the value it had before it was put away
    /// (`DefTable::put_away`): for the copies nothing changes.
    ///
    /// # Safety
    ///
    /// As [`Slots::set`]'s.
    pub(crate) unsafe fn read_back(&self, i: usize, x: T) {
        match &self.packed {
            // SAFETY: the caller's promise; the slot is empty.
            Some(p) if !p.filled(i) => unsafe { p.fill(i, x) },
            _ => unreachable!("ICE: definition {i} read back where it is"),
        }
    }

    /// Copies of a table share these slots from now on: none is filled or written any more, by the
    /// one way there is without `&mut self` ([`Slots::set`]).
    pub(crate) fn seal(mut self) -> Self {
        self.sealed = true;
        self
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
        match &mut self.packed {
            Some(p) => p.get_mut(i),
            // SAFETY: as in `get`, with `&mut self`.
            None => Some(unsafe { (*self.ptr.as_ptr().add(i)).assume_init_mut() }),
        }
    }

    pub(crate) fn push(&mut self, x: T) {
        if let Some(p) = &mut self.packed {
            p.push(x);
            self.len += 1;
            return;
        }
        // SAFETY: the parts are this vector's own; it is taken apart again at once.
        let mut v = std::mem::ManuallyDrop::new(unsafe {
            Vec::from_raw_parts(self.ptr.as_ptr(), self.len, self.cap)
        });
        v.push(MaybeUninit::new(x));
        self.ptr = NonNull::new(v.as_mut_ptr()).unwrap_or(NonNull::dangling());
        (self.len, self.cap) = (v.len(), v.capacity());
        self.quick = self.len;
        self.sync();
    }

    /// The values one after another, as a table built in memory has them, when all are filled: panics
    /// otherwise, and nothing changed. A panic while a value is copied (one that has the common value)
    /// leaves a table without slots.
    fn unpack(&mut self) {
        let Some(p) = &self.packed else {
            return;
        };
        assert!(
            (0..self.len).all(|i| p.filled(i)),
            "ICE: a definition table taken with entries not decoded"
        );
        let whole = std::mem::take(self);
        let values = whole.packed.into_iter().flat_map(Packed::into_values);
        let all = Slots::from_vec(values.collect());
        *self = Slots {
            wrote: whole.wrote,
            sealed: whole.sealed,
            ..all
        };
    }

    /// Every slot to write, when all are filled (panics otherwise).
    #[cfg(test)]
    pub(crate) fn all_mut(&mut self) -> &mut [T] {
        self.unpack();
        if let Some(w) = &mut self.wrote {
            (0..self.len).for_each(|i| w.note(i));
        }
        // SAFETY: every slot is initialized, `MaybeUninit<T>` has `T`'s layout, and `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().cast::<T>(), self.len) }
    }

    /// Every slot to write, with its number, but those that have the common value ([`Self::put_common`]).
    pub(crate) fn own_mut(&mut self) -> impl Iterator<Item = (usize, &mut T)> {
        if let Some(w) = &mut self.wrote {
            (0..self.len).for_each(|i| w.note(i));
        }
        let (all, own) = match &mut self.packed {
            Some(p) => (&mut [][..], Some(p.own_mut())),
            // SAFETY: without `packed` every slot in `ptr` is initialized, `MaybeUninit<T>` has `T`'s
            // layout, and `&mut self`.
            None => {
                let ptr = self.ptr.as_ptr().cast::<T>();
                (
                    unsafe { std::slice::from_raw_parts_mut(ptr, self.len) },
                    None,
                )
            }
        };
        all.iter_mut().enumerate().chain(own.into_iter().flatten())
    }

    /// The slots' values but the common one, and where each slot's is among them (`none`: it has the
    /// common value), where there may be such; else every value. All are filled (panics otherwise).
    pub(crate) fn into_own(mut self, none: u32) -> (Vec<T>, Option<Vec<u32>>) {
        match self.packed.take() {
            Some(p) => {
                let (values, at) = p.into_own(none);
                (values, Some(at))
            }
            None => (self.into_vec(), None),
        }
    }

    /// Every slot's value, when all are filled (panics otherwise).
    pub(crate) fn into_vec(mut self) -> Vec<T> {
        self.unpack();
        let (ptr, len, cap) = (self.ptr.as_ptr(), self.len, self.cap);
        let mut me = std::mem::ManuallyDrop::new(self);
        // The list is freed here; the slots go to the vector.
        drop(me.wrote.take());
        // SAFETY: every slot is initialized, and `MaybeUninit<T>` has `T`'s layout.
        unsafe { Vec::from_raw_parts(ptr.cast::<T>(), len, cap) }
    }
}

impl<T: Clone> Slots<T> {
    /// Slots with copies of the values these have, but for those `leave` names, which are empty.
    pub(crate) fn but_for(&self, leave: impl Fn(usize) -> bool) -> Self {
        let slots = Slots::empty(self.len);
        for i in (0..self.len).filter(|&i| !leave(i)) {
            if let Some(x) = self.get(i) {
                // SAFETY: a copy of a value of these very slots.
                unsafe { slots.set(i, x.clone()) };
            }
        }
        slots
    }

    /// Writes to slot `i`, filled or not, the value `x` gives, which many slots have: a unit's table has it
    /// once for all of them. Every call gives an equal one.
    ///
    /// # Safety
    ///
    /// As [`Slots::set`]'s: it is valid for the type these slots were made with.
    pub(crate) unsafe fn put_common(&mut self, i: usize, x: impl FnOnce() -> T) {
        assert!(i < self.len, "ICE: definition {i} past the table's end");
        assert!(
            !self.sealed,
            "ICE: definition {i} written where copies share it"
        );
        match &mut self.packed {
            // SAFETY: the caller's promise.
            Some(p) => unsafe { p.share(i, x) },
            // SAFETY: the caller's promise.
            None => unsafe { self.put(i, x()) },
        }
        if let Some(w) = &mut self.wrote {
            w.note(i);
        }
    }
}

impl<T: Clone> Clone for Slots<T> {
    fn clone(&self) -> Self {
        let values = (0..self.quick).map(|i| self.get(i).expect("ICE: a slot without its value"));
        let mut s = Slots::from_vec(values.cloned().collect());
        (s.len, s.packed, s.wrote) = (self.len, self.packed.clone(), self.wrote.clone());
        s
    }
}

impl<T> FromIterator<T> for Slots<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Slots::from_vec(iter.into_iter().collect())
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
}
