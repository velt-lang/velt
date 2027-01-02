//! The lock set (std's read_mode.velt): the counted types a value inside an `RwLock<T>` can
//! reach. Code that may run in a `read` callback counts and writes their objects by read mode's
//! rules (rc.rs), which leave the objects other readers read (the store) uncounted and
//! unwritten, so readers on many threads share them without copies or atomics. An `RwLock<T>` whose `T` can
//! reach what the compiler cannot follow there (a function or interface value, a class in a
//! hierarchy, a weak-capable, proxiable or freezable type, a promise) is *exclusive*: `read`
//! takes the lock exclusively, as `write` does. So is one that reaches a record that may be a view,
//! which a read of the whole writes (`Cx::read_writes`), and one of records whose objects can link to each other:
//! no collector tracks what readers share, and it would have to free those.

use rustc_hash::FxHashSet;

use velt_sema::hir::{DefId, TyId, TyKind};

use super::Boxing;
use crate::lower::{record, Cx};

impl Cx<'_> {
    /// Record that `t` is the value type of an `RwLock` the program makes or locks.
    pub(in crate::lower) fn note_lock_value(&mut self, t: TyId) {
        self.facts.lock_values.insert(t);
    }

    /// The lock set and the exclusive locks of `next` (whose counted, weak and proxy sets are
    /// final for this pass).
    pub(super) fn close_locks(&mut self, next: &mut Boxing) {
        next.lock_values
            .extend(self.facts.lock_values.iter().copied());
        let values: Vec<TyId> = next.lock_values.all(record::between()).copied().collect();
        // Where code in read mode calls a function value, every class hierarchy, array and
        // object type a shared read's value reaches is counted, also one nothing aliases: read
        // mode tells the store's objects from a reader's own by their count word (the write
        // barrier, `LOCAL`), and the function value may write any of them, which sema cannot
        // see. Elsewhere sema rejects the writes, and only what is shared is counted.
        next.read_indirect |= self.facts.read_indirect.get();
        if next.read_indirect.get() {
            for &v in &values {
                self.count_reached(next, v);
            }
        }
        for v in values {
            let mut roots = FxHashSet::default();
            let mut boxes = FxHashSet::default();
            if self.lock_reach(next, v, &mut roots, &mut boxes) {
                next.lock_roots.extend(roots);
                next.lock_boxes.extend(boxes);
            } else {
                next.lock_exclusive.insert(v);
            }
        }
    }

    /// Make the class hierarchies, arrays and object types `v` reaches counted in `next`, unless
    /// `v`'s `read` is exclusive (it reaches what read mode cannot follow).
    fn count_reached(&mut self, next: &mut Boxing, v: TyId) {
        let mut reached = vec![];
        if !self.lock_reach_all(next, v, &mut reached) {
            return;
        }
        // Counted as sharing them would count them (classes by hierarchy, objects and arrays
        // as boxes).
        let mut work = reached;
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            if seen.insert(t) {
                self.close_share(t, next, &mut work);
            }
        }
    }

    /// Whether a lock of `next` is exclusive for a weak or proxy fact alone. Those are found by walking
    /// counted types, so in a lowering that started from a seed (seed.rs) the seed may be why, and
    /// readers would wait for each other where a cold build lets them read together. A lock that is
    /// exclusive by the shape of its value is so in both.
    pub(in crate::lower) fn excludes_by_facts(&mut self, next: &Boxing) -> bool {
        let exclusive: Vec<TyId> = next
            .lock_exclusive
            .all(record::between())
            .copied()
            .collect();
        (exclusive.into_iter()).any(|v| self.lock_reach_by(None, v, &mut vec![]))
    }

    /// [`lock_reach`](Self::lock_reach) collecting every class, array and object type `v`
    /// reaches, counted or not, into `reached`.
    fn lock_reach_all(&mut self, b: &Boxing, v: TyId, reached: &mut Vec<TyId>) -> bool {
        self.lock_reach_by(Some(b), v, reached)
    }

    /// [`lock_reach_all`](Self::lock_reach_all); `None`: as if nothing were weak-capable or a proxy.
    pub(super) fn lock_reach_by(
        &mut self,
        b: Option<&Boxing>,
        v: TyId,
        reached: &mut Vec<TyId>,
    ) -> bool {
        let mut seen = FxHashSet::default();
        let mut work = vec![v];
        let mut records = false;
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            if b.is_some_and(|b| self.proxiable_in(b, t)) {
                return false;
            }
            let parts = match self.kind(t) {
                TyKind::Shared(_) | TyKind::Str => continue,
                TyKind::Dyn(..)
                | TyKind::FnPtr { .. }
                | TyKind::Closure(_)
                | TyKind::Promise(..) => return false,
                TyKind::Adt(d, _) if self.is_class(t) => {
                    let root = self.class_root(d);
                    let is_weak = b.is_some() && self.weak_class(t).is_some();
                    if root != d || self.has_subclasses(d) || is_weak {
                        return false;
                    }
                    records |= self.is_record(t);
                    if self.read_writes(b.unwrap_or(&self.boxing), t) {
                        return false;
                    }
                    reached.push(t);
                    self.held_part_types(t)
                }
                TyKind::Array(e) => {
                    reached.push(t);
                    vec![e]
                }
                TyKind::Adt(..) => {
                    reached.push(t);
                    self.part_types(t)
                }
                _ => self.part_types(t),
            };
            work.extend(parts);
        }
        !(records && self.may_cycle(v))
    }

    /// May a read of a whole `t` (`JSON.stringify`, `Object.values`, a copy) write it? A record that is a
    /// view builds its mirror anew (record_view.rs): two readers at once would both. (One made by a
    /// literal turns into a plain one then; in a value readers share there is none:
    /// [`plain_literals`](Self::plain_literals). Under `velt dev` there may be: an edit brings the lock
    /// to a program whose records are made.)
    fn read_writes(&self, b: &Boxing, t: TyId) -> bool {
        let t = self.ph_rep(t);
        b.record_views.contains(&t) || self.jit && b.record_shaped.contains(&t)
    }

    /// Is a record of the type `t` that a literal makes a plain one from the start
    /// (record_shaped.rs)? Where the value of an `RwLock` whose readers run at once may hold one: a
    /// read of the whole record would turn it into a plain one, beside other readers.
    pub(in crate::lower) fn plain_literals(&mut self, t: TyId) -> bool {
        if self.jit {
            return false;
        }
        let t = self.ph_rep(t);
        record::answer("plain_literals", t, |o| {
            let values: Vec<TyId> = (self.boxing.lock_values.all(o).copied())
                .filter(|v| !self.boxing.lock_exclusive.contains(v))
                .collect();
            values.into_iter().any(|v| {
                let mut reached = vec![];
                self.lock_reach_by(None, v, &mut reached);
                reached.into_iter().any(|r| self.ph_rep(r) == t)
            })
        })
    }

    /// Collect the counted types `v` reaches into `roots` (class hierarchies) and `boxes`;
    /// false when a `read` of a `v` cannot run beside others (module docs).
    pub(super) fn lock_reach(
        &mut self,
        b: &Boxing,
        v: TyId,
        roots: &mut FxHashSet<DefId>,
        boxes: &mut FxHashSet<TyId>,
    ) -> bool {
        let mut seen = FxHashSet::default();
        let mut work = vec![v];
        let mut records = false;
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            if self.proxiable_in(b, t) {
                return false;
            }
            let parts = match self.kind(t) {
                // Counted atomically, never by a reader's plain count.
                TyKind::Shared(_) | TyKind::Str => continue,
                TyKind::Dyn(..)
                | TyKind::FnPtr { .. }
                | TyKind::Closure(_)
                | TyKind::Promise(..) => return false,
                TyKind::Adt(d, _) if self.is_class(t) => {
                    let root = self.class_root(d);
                    if root != d || self.has_subclasses(d) || self.weak_class(t).is_some() {
                        return false;
                    }
                    if b.roots.contains(&root) {
                        if b.weak_roots.contains(&root) {
                            return false;
                        }
                        roots.insert(root);
                    }
                    records |= self.is_record(t);
                    if self.read_writes(b, t) {
                        return false;
                    }
                    self.held_part_types(t)
                }
                TyKind::Array(e) => {
                    if self.counted_in(b, t) {
                        // A frozen array's mark (frozen_mark.rs) shares no count word with
                        // read mode.
                        if b.weak.contains(&t) || b.frozen_arrays.contains(&t) {
                            return false;
                        }
                        boxes.insert(t);
                    }
                    vec![e]
                }
                _ => {
                    if self.counted_in(b, t) {
                        // A frozen mark (frozen_mark.rs) shares no count word with read mode.
                        let frozen = matches!(self.raw_kind(t), TyKind::Adt(d, _) if self.marked(crate::lower::std_defs::not_there::Mark::Freezable, *d));
                        if b.weak.contains(&t) || frozen {
                            return false;
                        }
                        boxes.insert(t);
                    }
                    self.part_types(t)
                }
            };
            work.extend(parts);
        }
        !(records && self.may_cycle(v))
    }

    /// Does the program have a lock set (an `RwLock` whose readers run at once, also one whose
    /// value holds nothing counted yet: its readers' code is built in read mode, which tells
    /// whether they call a function value, `Boxing::read_indirect`)?
    pub(in crate::lower) fn has_lock_set(&self) -> bool {
        let b = &self.boxing;
        record::answer("has_lock_set", (), |o| {
            !b.lock_roots.is_empty()
                || !b.lock_boxes.is_empty()
                || (b.lock_values.all(o)).any(|v| !b.lock_exclusive.contains(v))
        })
    }

    /// Is `t` in the lock set: are its counts and writes read-mode aware (module docs)?
    pub(in crate::lower) fn lock_counted(&self, t: TyId) -> bool {
        if self.boxing.lock_roots.is_empty() && self.boxing.lock_boxes.is_empty() {
            return false;
        }
        let t = self.ph_rep(t);
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => {
                self.boxing.lock_roots.contains(&self.class_root(*d))
            }
            _ => self.boxing.lock_boxes.contains(&t),
        }
    }

    /// May a value of type `t` reach a lock-set object?
    pub(in crate::lower) fn reaches_lock_set(&mut self, t: TyId) -> bool {
        if self.boxing.lock_roots.is_empty() && self.boxing.lock_boxes.is_empty() {
            return false;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            if self.lock_counted(t) {
                return true;
            }
            let parts = match self.kind(t) {
                TyKind::Shared(_) | TyKind::Str => continue,
                // What they hold is not followed here: may be.
                TyKind::Dyn(..)
                | TyKind::FnPtr { .. }
                | TyKind::Closure(_)
                | TyKind::Promise(..) => return true,
                TyKind::Array(e) => vec![e],
                _ => self.part_types(t),
            };
            work.extend(parts);
        }
        false
    }

    /// May `read` on an `RwLock` of `v` run beside other readers (module docs)?
    pub(in crate::lower) fn shared_reads(&self, v: TyId) -> bool {
        let v = self.ph_rep(v);
        self.boxing.lock_values.contains(&v) && !self.boxing.lock_exclusive.contains(&v)
    }
}
