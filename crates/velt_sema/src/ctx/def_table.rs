//! A table indexed by `DefId` whose first entries can be frozen (#2943 M1, units in sema).
//!
//! Units are checked in dependency order, so a finished unit's definitions are a prefix of the
//! table: `frozen_below` marks it. Reads are as with a `Vec` (indexing, `get`, `iter`); every
//! way to write (`IndexMut`, `get_mut`, `iter_mut`) checks the mark. A write below it
//! is a later unit changing a finished one, which the build architecture forbids
//! (docs/internals/design/build-architecture.md "The rule"). What happens then is set by
//! `VELT_UNITS_FREEZE`: `panic` stops with an ICE; anything else (the default, `report`) counts the
//! write by the caller's location, and [`report`] prints the counts at the end of a check, so one
//! run over the goldens lists every place that still writes across the boundary.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::{Index, IndexMut};
use std::panic::Location;
use std::rc::Rc;

use super::slots::Slots;
use crate::any_iface_sites::{Key, Scan};

/// A `Vec<T>` indexed by `DefId` number, with a frozen prefix, whose entries may be decoded on
/// first use from a unit kept on disk ([`Lazy`]).
#[derive(Clone)]
pub(crate) struct DefTable<T> {
    items: Slots<T>,
    /// Where the entries not decoded yet are (`None`: every entry is there).
    lazy: Option<Rc<Lazy<T>>>,
    /// Entries below this index belong to finished units: 0 while nothing is frozen.
    frozen_below: u32,
    /// The entries below it that are the program's again ([`DefTable::thaw_one`]).
    thawed: rustc_hash::FxHashSet<u32>,
    /// What was read out of entries and is good until they are written ([`DefTable::kept`]).
    kept: RefCell<Kept>,
    /// The entries as they were when copies of the table were made ([`DefTable::share`]): an
    /// entry not in `items` is read there, and copied to `items` when it is first written.
    under: Option<Rc<Layer<T>>>,
    /// `T::clone`, of a table that is shared.
    /// Without its type, as `slots::Free` keeps its own: the table stays covariant.
    clone_entry: Option<unsafe fn(*const (), *mut ())>,
    /// The shared entries lent now ([`DefTable::lend`]): a table's own would be missing meanwhile, so
    /// a pass that asks for one goes by another answer in a reload than in a whole check.
    #[cfg(debug_assertions)]
    lent: RefCell<Vec<u32>>,
}

/// What `any_iface_sites` reads out of each body of a table: empty past its end, and for an entry
/// written since.
#[derive(Clone, Default)]
struct Kept {
    /// What the scans depend on beside their bodies ([`DefTable::kept_for`]).
    key: Key,
    scans: Vec<Option<Rc<Scan>>>,
}

/// EXPERIMENT (#2943 M2): the encoded entries of a table read from a unit, each decoded on its
/// first use (`units::codec`, `DefTable`'s codec).
pub(crate) struct Lazy<T> {
    src: Rc<crate::units::codec::Src>,
    /// Where the first entry starts in `src`'s bytes, and where the list is of where each ends,
    /// from there.
    start: usize,
    ends: usize,
    decode: fn(&crate::units::codec::Src, std::ops::Range<usize>) -> T,
}

impl<T> Lazy<T> {
    pub(crate) fn new(
        src: Rc<crate::units::codec::Src>,
        start: usize,
        ends: usize,
        decode: fn(&crate::units::codec::Src, std::ops::Range<usize>) -> T,
    ) -> Self {
        Lazy {
            src,
            start,
            ends,
            decode,
        }
    }

    /// Where entry `i` is in the unit's bytes.
    fn range(&self, i: usize) -> std::ops::Range<usize> {
        let end = |i| {
            self.start + crate::units::codec::words::word(&self.src.bytes, self.ends, i) as usize
        };
        let lo = match i {
            0 => self.start,
            _ => end(i - 1),
        };
        lo..end(i)
    }

    /// Entry `i`, decoded.
    fn get(&self, i: usize) -> T {
        (self.decode)(&self.src, self.range(i))
    }
}

/// What a table held when it was shared, over what it shared before.
struct Layer<T> {
    slots: Slots<T>,
    below: Option<Rc<Layer<T>>>,
}

/// A function lent to be read ([`DefTable::lend`]).
pub(crate) struct Lent(Held);

/// (One at a time, on the stack: a box would cost more than its room.)
#[allow(clippy::large_enum_variant)]
enum Held {
    Own(crate::hir::Def),
    /// In one of `_layers`, which are never written ([`Slots::seal`]) and are there as long as this is.
    Shared {
        f: std::ptr::NonNull<crate::hir::FnDef>,
        _layers: Rc<Layer<Option<crate::hir::Def>>>,
    },
}

impl std::ops::Deref for Lent {
    type Target = crate::hir::FnDef;

    #[inline]
    fn deref(&self) -> &crate::hir::FnDef {
        match &self.0 {
            Held::Own(crate::hir::Def::Fn(f)) => f,
            Held::Own(_) => unreachable!("ICE: only a function is lent"),
            // SAFETY: a filled slot of a sealed layer stays where it is, unwritten, while the
            // layer lives, and this holds the layer.
            Held::Shared { f, .. } => unsafe { f.as_ref() },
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

impl<T> DefTable<Option<T>> {
    /// Put `x` in entry `i`, frozen or not, without decoding what was there: by units, the stub
    /// of a std function the program doesn't reach (`lazy_std::units_stubs`), which is what a
    /// whole-program check has there.
    pub(crate) fn put_stub(&mut self, i: usize, x: T) {
        self.written(i);
        // SAFETY: the caller's value is of the table's own type.
        unsafe { self.items.put(i, Some(x)) };
    }

    /// Does entry `i` hold a value, told without decoding it: an entry not decoded yet holds one
    /// when its encoding is longer than `None`'s one byte (`Option`'s codec).
    pub(crate) fn holds(&self, i: usize) -> bool {
        if let Some(x) = self.items.get(i).or_else(|| self.under(i)) {
            return x.is_some();
        }
        match &self.lazy {
            Some(lazy) => lazy.range(i).len() > 1,
            None => false,
        }
    }
}

impl<T> std::fmt::Debug for Lazy<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Lazy")
    }
}

impl<T> std::fmt::Debug for DefTable<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DefTable({} entries)", self.len())
    }
}

impl<T> Default for DefTable<T> {
    fn default() -> Self {
        DefTable {
            items: Slots::default(),
            lazy: None,
            frozen_below: 0,
            thawed: Default::default(),
            kept: Default::default(),
            under: None,
            clone_entry: None,
            #[cfg(debug_assertions)]
            lent: Default::default(),
        }
    }
}

impl<T> DefTable<T> {
    /// A table of `n` entries, each decoded by `lazy` when first used.
    pub(crate) fn lazy(n: usize, lazy: Lazy<T>) -> Self {
        decoded::held(n);
        DefTable {
            items: Slots::empty(n),
            lazy: Some(Rc::new(lazy)),
            frozen_below: 0,
            thawed: Default::default(),
            kept: Default::default(),
            under: None,
            clone_entry: None,
            #[cfg(debug_assertions)]
            lent: Default::default(),
        }
    }

    /// Entry `i`, decoded if it wasn't.
    #[inline]
    fn at(&self, i: usize) -> &T {
        match self.items.get(i) {
            Some(x) => x,
            None => self.decode(i),
        }
    }

    #[cold]
    fn decode(&self, i: usize) -> &T {
        #[cfg(debug_assertions)]
        assert!(
            !self.lent.borrow().contains(&(i as u32)),
            "ICE: definition {i} asked for while it is lent"
        );
        if let Some(x) = self.under(i) {
            return x;
        }
        if decoded::every_read() {
            // `VELT_UNITS_DECODE_TRACE=all`: a read decodes a copy, kept nowhere, so that every
            // read of an entry not written yet is traced, not only the first.
            let lazy = self
                .lazy
                .as_ref()
                .expect("ICE: a definition table entry left empty");
            decoded::trace::<T>();
            return Box::leak(Box::new(lazy.get(i)));
        }
        self.fill(i)
    }

    /// Entry `i` of the part all copies share.
    fn under(&self, i: usize) -> Option<&T> {
        let mut at = self.under.as_deref();
        while let Some(layer) = at {
            if let Some(x) = (i < layer.slots.len())
                .then(|| layer.slots.get(i))
                .flatten()
            {
                return Some(x);
            }
            at = layer.below.as_deref();
        }
        None
    }

    /// Entry `i`, decoded into its slot if it wasn't.
    fn fill(&self, i: usize) -> &T {
        if let Some(x) = self.items.get(i) {
            return x;
        }
        if let Some(x) = self.under(i) {
            let clone = self.clone_entry.expect("ICE: a shared table");
            let mut copy = std::mem::MaybeUninit::<T>::uninit();
            // SAFETY: `clone` is `clone_to::<T>` (`share`), which fills `copy` with a value of the
            // table's own type.
            unsafe {
                clone(std::ptr::from_ref(x).cast(), copy.as_mut_ptr().cast());
                self.items.set(i, copy.assume_init());
            }
            return self.items.get(i).expect("ICE: copied entry");
        }
        let lazy = self
            .lazy
            .as_ref()
            .expect("ICE: a definition table entry left empty");
        // SAFETY: the table's own decoder: its values borrow the unit's arena, which outlives
        // the table (`Reader::over_unit`'s contract), so they are valid for the type the table
        // was made with.
        unsafe { self.items.set(i, lazy.get(i)) };
        decoded::count();
        decoded::trace::<T>();
        self.items.get(i).expect("ICE: decoded entry")
    }

    /// Entry `i` to write, decoded if it wasn't.
    fn at_mut(&mut self, i: usize) -> &mut T {
        self.written(i);
        self.fill(i);
        self.items.get_mut(i).expect("ICE: decoded entry")
    }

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

    /// What was kept of entry `i` is no longer so.
    #[inline]
    fn written(&mut self, i: usize) {
        if let Some(scan) = self.kept.get_mut().scans.get_mut(i) {
            *scan = None;
        }
    }

    /// The scans kept from now on depend on `key`: those of another are dropped.
    pub(crate) fn kept_for(&mut self, key: &Key) {
        let kept = self.kept.get_mut();
        if kept.key != *key {
            kept.scans.clear();
            kept.key = key.clone();
        }
    }

    /// What `scan` reads out of entry `i`, kept until the entry is written. `scan` depends on
    /// nothing else that changes but what [`Self::kept_for`] was told.
    pub(crate) fn kept(&self, i: usize, scan: impl FnOnce(&T) -> Option<Scan>) -> Option<Rc<Scan>> {
        if let Some(Some(s)) = self.kept.borrow().scans.get(i) {
            return Some(s.clone());
        }
        let s = Rc::new(scan(self.at(i))?);
        let scans = &mut self.kept.borrow_mut().scans;
        if scans.len() <= i {
            scans.resize(self.items.len(), None);
        }
        scans[i] = Some(s.clone());
        Some(s)
    }

    /// Decode every entry not decoded yet.
    fn decode_all(&self) {
        if self.items.full() {
            return;
        }
        for i in 0..self.items.len() {
            self.fill(i);
        }
    }

    /// Freeze every entry there is now.
    pub(crate) fn freeze(&mut self) {
        self.frozen_below = self.items.len() as u32;
    }

    /// Lift the freeze (the program-level stage after every unit, which may write anywhere).
    pub(crate) fn thaw(&mut self) {
        self.frozen_below = 0;
    }

    /// Is entry `i` in the frozen prefix?
    pub(crate) fn is_frozen(&self, i: usize) -> bool {
        i < self.frozen_below as usize && !self.thawed.contains(&(i as u32))
    }

    /// Lift the freeze of entry `i` alone: a function of std's whose body is the program's to
    /// check (`units::glue`).
    pub(crate) fn thaw_one(&mut self, i: usize) {
        self.thawed.insert(i as u32);
    }

    pub(crate) fn push(&mut self, item: T) {
        self.items.push(item);
    }

    #[track_caller]
    pub(crate) fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.check(i);
        (i < self.items.len()).then(|| self.at_mut(i))
    }

    /// Every entry, to write: a whole-table write while a prefix is frozen is counted once.
    #[track_caller]
    pub(crate) fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        if self.frozen_below > 0 {
            violation(Location::caller());
        }
        self.kept.get_mut().scans.clear();
        self.decode_all();
        self.items.all_mut().iter_mut()
    }

    /// Every entry, uncounted.
    pub(crate) fn items_all(&self) -> Iter<'_, T> {
        Iter {
            table: self,
            front: 0,
            back: self.items.len(),
        }
    }

    /// The entries there are without decoding any, with their indices: every entry of a table
    /// not read from a unit, else the program's own and those of the unit read so far.
    pub(crate) fn iter_read(&self) -> impl Iterator<Item = (usize, &T)> {
        (0..self.items.len())
            .filter_map(|i| Some((i, self.items.get(i).or_else(|| self.under(i))?)))
    }

    /// The entries, for `hir::Program`.
    pub(crate) fn into_vec(self) -> Vec<T> {
        self.decode_all();
        self.items.into_vec()
    }

    #[track_caller]
    fn check(&self, i: usize) {
        if self.is_frozen(i) {
            violation(Location::caller());
        }
    }
}

impl DefTable<Option<crate::hir::Def>> {
    /// Definition `i` taken out to be read while the rest of the context is changed; the caller
    /// gives it back as it was ([`DefTable::give_back`]), so this is no write of a frozen entry.
    pub(crate) fn lift(&mut self, i: usize) -> Option<crate::hir::Def> {
        self.at_mut(i).take()
    }

    /// Put back definition `i`, which [`DefTable::lift`] took out.
    pub(crate) fn give_back(&mut self, i: usize, def: crate::hir::Def) {
        *self.at_mut(i) = Some(def);
    }

    /// Function `d` to read while the context is used otherwise. One all copies share is read where
    /// it is, and stays unwritten; the table's own is taken out until [`DefTable::give`], as
    /// [`DefTable::lift`] does. Nothing may ask the table for `d` meanwhile.
    pub(crate) fn lend(&mut self, d: crate::hir::DefId) -> Option<Lent> {
        use crate::hir::Def;
        let i = d.0 as usize;
        if self.items.get(i).is_none() {
            if let Some(x) = self.under(i) {
                let Some(Def::Fn(f)) = x else { return None };
                let f = std::ptr::NonNull::from(f);
                let _layers = self.under.clone().expect("ICE: a shared table");
                #[cfg(debug_assertions)]
                self.lent.borrow_mut().push(d.0);
                return Some(Lent(Held::Shared { f, _layers }));
            }
        }
        if !matches!(self.at(i), Some(Def::Fn(_))) {
            return None;
        }
        let def = self.at_mut(i).take();
        def.map(|def| Lent(Held::Own(def)))
    }

    /// Function `d` back, which [`DefTable::lend`] gave.
    pub(crate) fn give(&mut self, d: crate::hir::DefId, lent: Lent) {
        match lent.0 {
            Held::Own(def) => *self.at_mut(d.0 as usize) = Some(def),
            Held::Shared { .. } => {
                #[cfg(debug_assertions)]
                self.lent.borrow_mut().retain(|l| *l != d.0);
            }
        }
    }

    /// Mark every entry not decoded yet absent, without decoding it: the std definitions a
    /// check by units that nothing lowers never read (`CheckOptions::check_only`), which the
    /// passes over every definition after the bodies would otherwise decode.
    pub(crate) fn absent_unread(&mut self) {
        if self.lazy.is_none() || self.items.full() {
            return;
        }
        for i in 0..self.items.len() {
            if self.items.get(i).or_else(|| self.under(i)).is_none() {
                // SAFETY: a `Def` holds no borrow.
                unsafe { self.items.put_common(i, || Some(crate::hir::Def::Absent)) };
            }
        }
    }

    /// Take the code out of every function, for a check whose program nothing lowers. It is not
    /// freed: the command ends with the check.
    pub(crate) fn leave_out_code(&mut self) {
        for i in 0..self.items.len() {
            if self.items.get(i).is_none() && self.under(i).is_some() {
                self.fill(i);
            }
            // (Asked first: to write an absent one would give it a value of its own.)
            if !matches!(self.items.get(i), Some(Some(crate::hir::Def::Fn(_)))) {
                continue;
            }
            if let Some(Some(crate::hir::Def::Fn(f))) = self.items.get_mut(i) {
                std::mem::forget(std::mem::take(&mut f.body.block.stmts));
                std::mem::forget(f.body.block.value.take());
            }
        }
    }

    /// Mark entry `i` absent (`hir::Def::Absent`), without decoding it: a build by units' std
    /// definition of a module the program doesn't load (`finalize::mark_absent`). One decoded
    /// already is marked too: which are depends on whether std's unit was just checked or loaded
    /// from disk.
    pub(crate) fn mark_absent(&mut self, i: usize) {
        self.written(i);
        // SAFETY: a `Def` holds no borrow, so `Some(Def::Absent)` is valid for the type the table
        // was made with.
        unsafe { self.items.put_common(i, || Some(crate::hir::Def::Absent)) };
    }
}

/// How many entries were decoded on demand, of how many the lazy tables held.
pub(crate) mod decoded {
    use std::cell::Cell;
    thread_local! {
        static N: Cell<usize> = const { Cell::new(0) };
        static HELD: Cell<usize> = const { Cell::new(0) };
    }
    pub(crate) fn count() {
        N.with(|n| n.set(n.get() + 1));
    }
    /// A lazy table of `n` entries was made.
    pub(super) fn held(n: usize) {
        HELD.with(|h| h.set(h.get() + n));
    }
    pub(crate) fn get() -> usize {
        N.with(Cell::get)
    }

    /// `VELT_UNITS_DECODE_TRACE`: [`report`] prints how many entries were decoded on demand
    /// (`count`), and with any other value also where each was first decoded, counted by the
    /// first two frames outside this table (a profiling aid; off, it is one check on the cold
    /// path).
    fn mode() -> Option<bool> {
        static ON: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VELT_UNITS_DECODE_TRACE").map(|v| v != "count"))
    }

    fn tracing() -> bool {
        mode() == Some(true)
    }

    /// `VELT_UNITS_DECODE_TRACE=all`: every read of an entry not written is decoded again and
    /// traced, so one run lists every place that reads the unit's entries, not only the first.
    pub(super) fn every_read() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| std::env::var_os("VELT_UNITS_DECODE_TRACE").is_some_and(|v| v == "all"))
    }

    thread_local! {
        static SITES: std::cell::RefCell<std::collections::BTreeMap<String, usize>> =
            const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    }

    pub(crate) fn trace<T>() {
        if !tracing() {
            return;
        }
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let mut frames = bt
            .lines()
            .map(str::trim)
            .filter_map(|l| l.split_once(": ").map(|(_, f)| f))
            .filter(|f| f.starts_with("velt_sema::") || f.starts_with("<velt_sema::"))
            .filter(|f| !f.contains("def_table") && !f.contains("core::ops::index"));
        let key = format!(
            "{} | {} <- {}",
            std::any::type_name::<T>().rsplit("::").next().unwrap_or(""),
            frames.next().unwrap_or("?"),
            frames.next().unwrap_or("?")
        );
        SITES.with(|s| *s.borrow_mut().entry(key).or_default() += 1);
    }

    /// Prints the number of entries decoded on demand and the traced first-decode sites to
    /// stderr, most first.
    pub(crate) fn report() {
        if mode().is_none() {
            return;
        }
        eprintln!("velt-decode: total {} of {}", get(), HELD.with(Cell::get));
        let sites = SITES.with(|s| std::mem::take(&mut *s.borrow_mut()));
        let mut v: Vec<_> = sites.into_iter().collect();
        v.sort_by_key(|s| std::cmp::Reverse(s.1));
        for (at, n) in v {
            eprintln!("velt-decode: {n:>7}  {at}");
        }
    }
}

impl<T> From<Vec<T>> for DefTable<T> {
    fn from(items: Vec<T>) -> Self {
        DefTable {
            items: items.into_iter().collect(),
            lazy: None,
            frozen_below: 0,
            thawed: Default::default(),
            kept: Default::default(),
            under: None,
            clone_entry: None,
            #[cfg(debug_assertions)]
            lent: Default::default(),
        }
    }
}

impl<T> DefTable<T> {
    /// Entry `i`, if there is one.
    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<&T> {
        (i < self.items.len()).then(|| self.at(i))
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// Every entry, to read (each decoded as the iteration reaches it: one skipped, by `nth`
    /// or `skip`, is not).
    pub(crate) fn iter(&self) -> Iter<'_, T> {
        self.items_all()
    }
}

/// [`DefTable::iter`]'s iterator.
pub(crate) struct Iter<'a, T> {
    table: &'a DefTable<T>,
    front: usize,
    back: usize,
}

impl<T> Clone for Iter<'_, T> {
    fn clone(&self) -> Self {
        Iter { ..*self }
    }
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;
    #[inline]
    fn next(&mut self) -> Option<&'a T> {
        if self.front >= self.back {
            return None;
        }
        self.front += 1;
        Some(self.table.at(self.front - 1))
    }
    fn nth(&mut self, n: usize) -> Option<&'a T> {
        self.front = self.front.saturating_add(n).min(self.back);
        self.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let n = self.back - self.front;
        (n, Some(n))
    }
}

impl<T> DoubleEndedIterator for Iter<'_, T> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        Some(self.table.at(self.back))
    }
}

impl<T> ExactSizeIterator for Iter<'_, T> {}

impl<'a, T> IntoIterator for &'a DefTable<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<T> Index<usize> for DefTable<T> {
    type Output = T;
    #[inline]
    fn index(&self, i: usize) -> &T {
        self.at(i)
    }
}

impl<T> IndexMut<usize> for DefTable<T> {
    #[track_caller]
    fn index_mut(&mut self, i: usize) -> &mut T {
        self.check(i);
        self.at_mut(i)
    }
}

thread_local! {
    /// Writes below a freeze in this thread's checks, by the caller's file and line (made text
    /// only when [`take_violations`] reports them: a check over a frozen unit counts thousands).
    static VIOLATIONS: RefCell<BTreeMap<(&'static str, u32), usize>> =
        const { RefCell::new(BTreeMap::new()) };
}

/// `VELT_UNITS_FREEZE=panic`: a write below a freeze panics, read once.
fn freeze_panics() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_UNITS_FREEZE").is_some_and(|v| v == "panic"))
}

/// A change to a finished unit that isn't a write to its tables (a slot it would need), counted as
/// a write there is.
#[track_caller]
pub(crate) fn crossing() {
    violation(Location::caller());
}

fn violation(at: &'static Location<'static>) {
    if freeze_panics() {
        panic!("ICE: a later unit writes a frozen definition at {at}");
    }
    let key = (at.file(), at.line());
    VIOLATIONS.with(|v| *v.borrow_mut().entry(key).or_default() += 1);
}

/// The writes below a freeze counted so far in this thread, by location (`file:line`), and
/// clears them.
pub(crate) fn take_violations() -> BTreeMap<String, usize> {
    let v = VIOLATIONS.with(|v| std::mem::take(&mut *v.borrow_mut()));
    v.into_iter()
        .map(|((file, line), n)| (format!("{file}:{line}"), n))
        .collect()
}

/// Prints the counted writes below a freeze to stderr (`velt-units:` lines), when there are any.
pub(crate) fn report() {
    let v = take_violations();
    if v.is_empty() {
        return;
    }
    if crate::units::at::quiet() {
        return;
    }
    eprintln!("velt-units: writes to frozen definitions");
    for (at, n) in v {
        eprintln!("velt-units: {n:>6}  {at}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_below_the_freeze_is_counted_where_it_is_made() {
        take_violations();
        let mut t: DefTable<u32> = vec![1, 2].into();
        t.freeze();
        t.push(3);
        t[2] = 30;
        assert!(take_violations().is_empty(), "a write above the freeze");
        t[0] = 10;
        let line = line!() - 1;
        let v = take_violations();
        assert_eq!(v.len(), 1, "{v:?}");
        let (at, n) = v.into_iter().next().unwrap();
        assert!(at.ends_with(&format!("def_table.rs:{line}")), "{at}");
        assert_eq!(n, 1);
        assert_eq!(t[0], 10, "reported, not refused");
    }

    #[test]
    fn a_whole_table_write_is_counted_while_frozen_and_thaw_lifts_the_freeze() {
        take_violations();
        let mut t: DefTable<u32> = vec![1, 2].into();
        t.freeze();
        let _ = t.iter_mut();
        assert_eq!(take_violations().len(), 1, "whole-table write while frozen");
        t.thaw();
        let _ = t.iter_mut();
        t[0] = 5;
        assert!(take_violations().is_empty());
    }
}

#[cfg(test)]
#[path = "def_table_shared_tests.rs"]
mod shared_tests;
