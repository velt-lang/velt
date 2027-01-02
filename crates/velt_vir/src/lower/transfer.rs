//! Thread transfer (docs/internals/design/semantics.md "Threads"). Counts are not
//! atomic, so a counted object must never be reachable from two threads. A value entering
//! another task (a `spawn` argument or capture, a channel send, the HTTP handler environment, a
//! value settled on a promise from another task, a promise's result) is *transferred*, in
//! place, by the transfer glue (glue/transfer.rs): what the sender holds the only reference to
//! moves as it is (count 1, checked at run time), and only what is still shared is deep-copied
//! for the task — like JS's structured clone at a worker boundary — and the sender's reference
//! released. So a uniquely owned disposable crosses without a copy, and
//! its `[Symbol.dispose]()` runs once (#122, #263).
//!
//! A deep copy of a value owning a `[Symbol.dispose]` resource calls the type's own `clone()`
//! (glue/clone.rs); one that has no `clone()` cannot be copied: sema rejects the visible cases
//! (a value still used after the boundary, velt_sema `ownership/boundary.rs`) and the transfer
//! glue panics on the rest instead of releasing the resource twice.
//!
//! One transfer copies an object it reaches several times once, keeping `p.x === p.y` and
//! copying a cycle as a cycle (std's transfer map, the `TransferRoot` glue): the clone and
//! transfer glue of counted objects look up and record copies while a transfer is under way;
//! only counted types a transfer can reach (boxing/transfers.rs) get the lookup in their clone
//! glue.
//!
//! A spawned call through a function value, vtable or interface passes its arguments with the
//! borrow ABI and the callee shares the ones it keeps, so the caller passes a copy instead and
//! releases it before the task starts ([`transfer_copy`](FnLower::transfer_copy),
//! `async_fn/tasks.rs` `spawn`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::{Cx, FnLower, Glue, Work};
use crate::lower::record::Overview;
use crate::vir::{self, Operand, Place, Ty};

impl Cx<'_> {
    /// Can a value of `t` reach a counted object (itself, or any part stored in it), a weak map
    /// or ref, or a promise whose result can? Only such values have anything to transfer.
    pub(super) fn holds_counted(&mut self, t: TyId) -> bool {
        self.holds_counted_in(t, false, &mut FxHashSet::default())
    }

    /// Has a value of `t` anything to transfer: a counted part ([`holds_counted`](Self::holds_counted))
    /// or a promise of any result? A promise of a plain value has nothing to copy, but a holder
    /// of a shared one is handed over to the other task (std/lang/hooks/sched_share_hand.velt),
    /// so the runtime must hear of it (#212).
    pub(super) fn transfers(&mut self, t: TyId) -> bool {
        self.holds_counted_in(t, true, &mut FxHashSet::default())
    }

    /// [`transfers`](Self::transfers) of a value transferred as a whole (a transfer root),
    /// recorded as a root whatever the answer: in a pass that does not count its parts yet, the
    /// next pass does, and the transfer's types (boxing/transfers.rs) are closed over the types
    /// that pass counts. Recorded only once the answer is yes, a root would join one pass late,
    /// and the counted types would take one more lowering pass of the whole program to settle.
    pub(super) fn root_transfers(&mut self, t: TyId) -> bool {
        self.note_transfer(t);
        self.transfers(t)
    }

    /// [`holds_counted`](Self::holds_counted) of a transfer root, recorded as for
    /// [`root_transfers`](Self::root_transfers).
    pub(super) fn root_holds_counted(&mut self, t: TyId) -> bool {
        self.note_transfer(t);
        self.holds_counted(t)
    }

    fn holds_counted_in(&mut self, t: TyId, promises: bool, seen: &mut FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        // A weak map or ref is not counted, but its transfer glue panics (glue/transfer.rs):
        // it cannot go to another thread, moved or copied. So does a generator object's, which
        // is counted only when the program also clones or shares it somewhere.
        // A class with a `weak` field: its transfer glue panics too (weak_fields.rs).
        if self.counted(t)
            || self.weak_class(t).is_some()
            || self.weak_holder(t).is_some()
            || self.is_generator_obj(t)
        {
            return true;
        }
        let parts = match self.kind(t) {
            // The implementor behind it may be any type.
            TyKind::Dyn(..) => return true,
            // Its env is counted (the transfer glue moves a unique one).
            TyKind::Closure(_) | TyKind::FnPtr { .. } => return true,
            TyKind::Array(e) | TyKind::Shared(e) => vec![e],
            // Its result reaches the awaiter on another task (`schedTransfer`, #160).
            TyKind::Promise(..) if promises => return true,
            TyKind::Promise(r, e) => vec![r, e],
            // The object behind it may be of any subclass, with fields of its own.
            TyKind::Adt(d, _) if self.is_class(t) && self.has_subclasses(d) => return true,
            _ => self.part_types(t),
        };
        parts
            .into_iter()
            .any(|p| self.holds_counted_in(p, promises, seen))
    }

    /// Can a value of `t` hold a reference cycle, or reach one, through its data: does its type reach
    /// itself through fields, elements, map entries and the fields of every subclass of a class it
    /// reaches? A copy the program makes of such a value is one as a transfer makes it
    /// (`copy_value`), so a cycle is copied as a cycle instead of recursing forever
    /// (#508). An interface value is followed into each type that implements it, and `any`,
    /// `unknown` and `object` may hold anything. Function values are not followed: a value that
    /// may hold one pays nothing for it (a scope per `clone()` cost a small object holding a
    /// function 29%), and a cycle through a closure's captures is
    /// `clone_rings`' to tell (clone_ring.rs).
    pub(super) fn may_cycle(&mut self, t: TyId) -> bool {
        self.may_cycle_in(t, &mut Vec::new(), &mut FxHashSet::default())
    }

    /// `path`: the types from the root to `t`, `done`: types known to reach no cycle.
    fn may_cycle_in(&mut self, t: TyId, path: &mut Vec<TyId>, done: &mut FxHashSet<TyId>) -> bool {
        if path.contains(&t) {
            return true;
        }
        if done.contains(&t) {
            return false;
        }
        let parts = match self.kind(t) {
            TyKind::Dyn(d, _) if self.hir.function() == Some(d) => vec![],
            TyKind::Closure(_) | TyKind::FnPtr { .. } => vec![],
            // What an error keeps of a `cause`, in a program that gives none.
            TyKind::Adt(d, _) if self.no_cause(d) => vec![],
            // `any`, `unknown` and `object` may hold any value.
            _ if self.is_dynamic(t) => return true,
            TyKind::Dyn(d, _) => {
                let Some(imps) = self.implementor_tys(d) else {
                    // A generic impl: what its implementor holds depends on its arguments.
                    return true;
                };
                imps
            }
            TyKind::Adt(d, _) if self.is_class(t) && self.has_subclasses(d) => {
                let Some(subs) = self.subclass_tys(d) else {
                    // A generic subclass: what it holds depends on its arguments.
                    return true;
                };
                let mut parts = self.part_types(t);
                parts.extend(subs);
                parts
            }
            TyKind::Array(e) | TyKind::Shared(e) => vec![e],
            TyKind::Map(k, v) => vec![k, v],
            TyKind::Promise(r, e) => vec![r, e],
            _ => self.part_types(t),
        };
        path.push(t);
        let found = parts.into_iter().any(|p| self.may_cycle_in(p, path, done));
        path.pop();
        if !found {
            done.insert(t);
        }
        found
    }

    /// The types that implement interface `d`, or `None` when an impl is generic.
    pub(super) fn implementor_tys(&mut self, d: DefId) -> Option<Vec<TyId>> {
        let impls = self.impls_of(d);
        let mut tys = vec![];
        for &i in impls.iter() {
            let imp = self.hir.imp(i);
            if imp.generics != 0 {
                return None;
            }
            tys.push(imp.ty);
        }
        Some(tys)
    }

    /// The types of the classes that extend class `d` directly, or `None` when one is generic.
    pub(super) fn subclass_tys(&mut self, d: DefId) -> Option<Vec<TyId>> {
        let mut subs = vec![];
        let o = super::record::never_kept("the classes extending a class directly");
        for (i, def) in self.hir.all_defs(o).iter().enumerate() {
            let hir::Def::Adt(a) = def else { continue };
            if !matches!(a.base.map(|b| self.raw_kind(b)), Some(TyKind::Adt(b, _)) if *b == d) {
                continue;
            }
            if a.absent || self.never_thrown(a) {
                continue;
            }
            if a.generics != 0 {
                return None;
            }
            subs.push(DefId(i as u32));
        }
        Some(
            subs.into_iter()
                .map(|s| self.intern(TyKind::Adt(s, vec![])))
                .collect(),
        )
    }

    /// Is `a` the class of a thrown value that is no `Error` (std/lang/hooks/thrown.velt), in a program
    /// that throws none? It extends `Error` and holds an `unknown`, but there is no value of it.
    pub(super) fn never_thrown(&self, a: &hir::AdtDef) -> bool {
        a.name == velt_common::std_item!(lang_hooks_thrown, "ThrownValue")
            && !self.std_used("thrownValue")
    }

    /// Can a value of `t` reach a function or interface value (the many-threads check,
    /// glue/many.rs)? A `shared<T>` was checked when it was made; a promise's result is not
    /// reachable from it.
    pub(super) fn reaches_fn(&mut self, t: TyId) -> bool {
        super::record::answer("reaches_fn", t, |_| self.find_reaches_fn(t))
    }

    fn find_reaches_fn(&mut self, t: TyId) -> bool {
        if let Some(&r) = self.reaches_fn_memo.get(&t) {
            return r;
        }
        #[cfg(test)]
        super::lower_profile::walk_answered("reaches_fn", t);
        let r = self.reaches_fn_in(t, &mut FxHashSet::default());
        self.reaches_fn_memo.insert(t, r);
        r
    }

    /// [`Cx::reaches_fn`] of `t` with the types in `seen` already looked through. Only an answer
    /// with nothing seen yet is the whole one, which `reaches_fn` keeps; a kept answer holds
    /// here too.
    fn reaches_fn_in(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if let Some(&r) = self.reaches_fn_memo.get(&t) {
            return r;
        }
        if !seen.insert(t) {
            return false;
        }
        let parts = match self.kind(t) {
            TyKind::Dyn(..) | TyKind::Closure(_) | TyKind::FnPtr { .. } => return true,
            TyKind::Shared(_) | TyKind::Promise(..) => return false,
            // What an error keeps of a `cause`, in a program that gives none.
            TyKind::Adt(d, _) if self.no_cause(d) => return false,
            TyKind::Array(e) => vec![e],
            TyKind::Adt(..) if self.is_class(t) => match self.class_family_fields(t) {
                Some(parts) => parts,
                None => return true,
            },
            _ => self.part_types(t),
        };
        parts.into_iter().any(|p| self.reaches_fn_in(p, seen))
    }

    /// Is a dynamic value (`any`, `unknown`, `object`) written in `t`, or in what its fields and
    /// elements are? A function's type says nothing of what it captured.
    pub(super) fn holds_any(&mut self, t: TyId) -> bool {
        let mut seen = FxHashSet::default();
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            if self.is_dynamic(t) {
                return true;
            }
            match self.kind(t) {
                TyKind::Dyn(..) | TyKind::Closure(_) | TyKind::FnPtr { .. } => {}
                TyKind::Array(e) | TyKind::Shared(e) => work.push(e),
                TyKind::Promise(r, e) => work.extend([r, e]),
                _ => work.extend(self.part_types(t)),
            }
        }
        false
    }

    /// Can the many-threads walk of an object of `t` (a class or a boxed type) lead back to an
    /// object of `t`: a part that reaches a function value (a closure may capture the object), a
    /// subclass's fields, or a part that holds a `t` again (glue/many.rs counts such objects)?
    pub(super) fn walk_reenters(&mut self, t: TyId) -> bool {
        super::record::answer("walk_reenters", t, |_| self.find_walk_reenters(t))
    }

    fn find_walk_reenters(&mut self, t: TyId) -> bool {
        if let Some(&r) = self.reenters_memo.get(&t) {
            return r;
        }
        #[cfg(test)]
        super::lower_profile::walk_answered("walk_reenters", t);
        let r = self.walk_reenters_now(t);
        self.reenters_memo.insert(t, r);
        r
    }

    fn walk_reenters_now(&mut self, t: TyId) -> bool {
        if let TyKind::Adt(d, _) = self.kind(t) {
            if self.is_class(t) && self.has_subclasses(d) {
                return true;
            }
        }
        let parts = self.part_types(t);
        let mut seen = FxHashSet::default();
        (parts.into_iter()).any(|p| self.reaches_fn(p) || self.holds_type(p, t, &mut seen))
    }

    /// The field the many-threads walk of a `t` object follows in a loop (glue/many.rs
    /// `many_check_chain`): a class with no subclass, whose last field of its own type (`T` or
    /// `T | null`, held as a pointer) is the chain's next node. `None`: walked by calls.
    pub(super) fn walk_tail(&mut self, t: TyId) -> Option<u32> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        if !self.is_class(t) || self.has_header(d) || self.is_generator_obj(t) {
            return None;
        }
        let tys = self.adt_field_tys(t);
        let own = |cx: &mut Self, f: TyId| {
            (f == t || matches!(cx.kind(f), TyKind::Option(e, _) if e == t))
                && cx.ty(f) == crate::vir::Ty::Ptr
        };
        (0..tys.len())
            .rev()
            .find(|&i| own(self, tys[i]) && self.weak_field(t, i as u32).is_none())
            .map(|i| i as u32)
    }

    /// Does a value of `p` hold a value of type `t` (through arrays, options, maps, structs and
    /// classes' fields)?
    fn holds_type(&mut self, p: TyId, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if p == t {
            return true;
        }
        if !seen.insert(p) {
            return false;
        }
        let parts = match self.kind(p) {
            TyKind::Shared(_) | TyKind::Promise(..) => return false,
            TyKind::Array(e) => vec![e],
            TyKind::Map(k, v) => vec![k, v],
            _ => self.part_types(p),
        };
        parts.into_iter().any(|q| self.holds_type(q, t, seen))
    }

    /// The types of `t`'s parts that a value of it can hold something in: all
    /// ([`part_types`](Self::part_types)), but for a `Record`'s accessors in a program that defines
    /// none (`Object.defineProperty`; std/lang/record/symbols.velt `[RECORD_PUT_ACCESSOR]`, the one place
    /// that makes them). That field is `null` in each of its records, and the function types in it
    /// say nothing of a `Record<string, string>`.
    pub(super) fn held_part_types(&mut self, t: TyId) -> Vec<TyId> {
        let mut parts = self.part_types(t);
        if self.is_record(t) && !self.std_used("recordAccessors") {
            let Some(at) = self.field_index(t, "accessors") else {
                super::ice("a `Record` without `accessors`");
            };
            parts.remove(at as usize);
        }
        parts
    }

    /// What a reference of class type `t` may hold, as the parts the walks' questions follow: its
    /// own fields, and each class of the program that extends it, as a type, so that what is asked
    /// of a class itself is asked of each subclass too (its own `clone()`, a resource without one)
    /// and its fields are followed in turn (#4154: a walk that took any class with a subclass for
    /// one reaching a function followed a cycle back through it). `None` when a subclass is
    /// generic: its fields depend on type arguments `t` doesn't give.
    pub(super) fn class_family_fields(&mut self, t: TyId) -> Option<Vec<TyId>> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return Some(self.part_types(t));
        };
        let mut parts = self.held_part_types(t);
        for s in self.subclasses(d) {
            let hir::Def::Adt(a) = self.hir.def(s) else {
                continue;
            };
            if a.absent || self.never_thrown(a) {
                continue;
            }
            if a.generics != 0 {
                return None;
            }
            parts.push(self.intern(TyKind::Adt(s, vec![])));
        }
        Some(parts)
    }

    /// Can a value of `t` reach what the many-threads check looks at (glue/many.rs): a function or
    /// interface value, or what its strict walk panics on, a lock or an `Atomic` held by value, a
    /// class whose `clone()` may change its object, a `g` or `y` regex or a resource without `clone()`?
    pub(super) fn reaches_held(&mut self, t: TyId) -> bool {
        self.reaches_held_in(t, &mut FxHashSet::default())
    }

    fn reaches_held_in(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        let parts = match self.kind(t) {
            TyKind::Dyn(..) | TyKind::Closure(_) | TyKind::FnPtr { .. } => return true,
            TyKind::Shared(_) | TyKind::Promise(..) => return false,
            TyKind::Array(e) => vec![e],
            TyKind::Adt(d, _) if super::atomic::is_atomic(self, d) || self.is_lock(t) => {
                return true
            }
            TyKind::Adt(..)
                if self.clone_may_change(t) || self.is_regexp(t) || self.uncopyable(t) =>
            {
                return true
            }
            TyKind::Adt(..) if self.is_class(t) => match self.class_family_fields(t) {
                Some(parts) => parts,
                None => return true,
            },
            _ => self.part_types(t),
        };
        parts.into_iter().any(|p| self.reaches_held_in(p, seen))
    }

    /// Is `t` the prelude's `Mutex` or `RwLock`?
    pub(super) fn is_lock(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return false;
        };
        matches!(self.hir.def(d), hir::Def::Adt(a)
            if a.name.starts_with(velt_common::std_dir!(prelude))
                && (a.name.ends_with("::Mutex") || a.name.ends_with("::RwLock")))
    }

    /// Is `t` the standard library's `RegExp`?
    pub(super) fn is_regexp(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return false;
        };
        matches!(self.hir.def(d), hir::Def::Adt(a)
            if velt_common::std_modules::is_std(&a.name) && a.name.ends_with("::RegExp"))
    }

    /// The index of field `name` of class or struct `t`.
    pub(super) fn field_index(&self, t: TyId, name: &str) -> Option<u32> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        match self.hir.def(d) {
            hir::Def::Adt(a) => (a.fields.iter())
                .position(|f| f.name == name)
                .map(|i| i as u32),
            _ => None,
        }
    }

    /// A deep copy of a `t` runs a class's own `clone()`, on one object from every thread calling a
    /// function in `shared(...)`. `RegExp`'s only reads strings, whose counts are atomic.
    pub(super) fn clone_may_change(&mut self, t: TyId) -> bool {
        let exempt = self.is_regexp(t);
        self.own_clone(t)
            .is_some_and(|m| !exempt || self.hir.changes_held().contains(&m))
    }

    /// Can a deep copy of a `t` call a class's own `clone()` (`own_clone`), or hold a promise?
    /// Then the copy is transferred in turn (glue/transfer_settle.rs `settle_copy`): what `clone()`
    /// returned may share objects, and a promise's copy is another holder of it, which is handed
    /// over to the other task (#212). Function and interface values may hold any type: assumed
    /// to.
    pub(super) fn reaches_own_clone(&mut self, t: TyId) -> bool {
        self.reaches_own_clone_in(t, &mut FxHashSet::default())
    }

    fn reaches_own_clone_in(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        let parts = match self.kind(t) {
            TyKind::Dyn(..) | TyKind::Closure(_) | TyKind::FnPtr { .. } => return true,
            TyKind::Promise(..) => return true,
            TyKind::Shared(_) => return false,
            TyKind::Adt(..) if self.own_clone(t).is_some() => return true,
            TyKind::Array(e) => vec![e],
            TyKind::Adt(d, _) if self.is_class(t) && self.has_subclasses(d) => return true,
            _ => self.part_types(t),
        };
        parts
            .into_iter()
            .any(|p| self.reaches_own_clone_in(p, seen))
    }

    /// Does a value of `t` own a resource that cannot be deep-copied: a value with a
    /// `[Symbol.dispose]()` hook and no `clone()` of its own (directly, or in a field, element
    /// or payload)? A promise can be copied: its copy is another holder of the same promise,
    /// which a transfer hands over to the other task (#212). Function and interface values are
    /// checked when they are copied (their environment's or implementor's own glue).
    pub(super) fn uncopyable(&mut self, t: TyId) -> bool {
        self.uncopyable_part(t).is_some()
    }

    /// The part of `t` that makes it `uncopyable`: the resource type.
    pub(super) fn uncopyable_part(&mut self, t: TyId) -> Option<TyId> {
        self.uncopyable_in(t, true, false, &mut FxHashSet::default())
    }

    /// The part of `t` that a function value capturing a `t` cannot share between threads
    /// calling it at once (glue/many.rs): an `uncopyable` resource, or a promise, which is
    /// awaited on one task.
    pub(super) fn unshareable_part(&mut self, t: TyId) -> Option<TyId> {
        self.uncopyable_in(t, true, true, &mut FxHashSet::default())
    }

    /// `uncopyable_part`, or with `honour_clones` false: the part through which a
    /// field-by-field copy of `t` would duplicate a resource (whatever `clone()` methods its
    /// classes have). With `promises`, a promise counts as such a part.
    fn uncopyable_in(
        &mut self,
        t: TyId,
        honour_clones: bool,
        promises: bool,
        seen: &mut FxHashSet<TyId>,
    ) -> Option<TyId> {
        if !seen.insert(t) {
            return None;
        }
        let parts = match *self.raw_kind(t) {
            TyKind::Promise(..) if promises => return Some(t),
            TyKind::Promise(..)
            | TyKind::Shared(_)
            | TyKind::Dyn(..)
            | TyKind::Closure(_)
            | TyKind::FnPtr { .. } => return None,
            TyKind::Adt(d, _) => {
                if honour_clones && self.own_clone(t).is_some() {
                    return None;
                }
                if self.dispose_of(d).is_some() {
                    return Some(t);
                }
                self.part_types(t)
            }
            TyKind::Array(e) => vec![e],
            _ => self.part_types(t),
        };
        parts
            .into_iter()
            .find_map(|p| self.uncopyable_in(p, honour_clones, promises, seen))
    }

    /// The class's own `clone()` method (declared on the class itself, no parameters, not
    /// async, cannot throw, returns the class) when the class owns a resource that a
    /// field-by-field copy would duplicate (a `[Symbol.dispose]` hook, its own or a part's, or
    /// a promise), and std's `RegExp`'s: what a deep copy of an instance calls instead (#122,
    /// #3883). Any other class is deep-copied field by field whatever its `clone()` does, so a
    /// shallow `clone()` cannot leave a deep copy sharing objects (a copy for another thread
    /// least of all).
    pub(super) fn own_clone(&mut self, t: TyId) -> Option<DefId> {
        super::record::answer("own_clone", t, |o| self.find_own_clone(t, o))
    }

    fn find_own_clone(&mut self, t: TyId, o: Overview<'_>) -> Option<DefId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        if !self.is_class(t) {
            return None;
        }
        if let Some(&m) = self.honoured_clones.get(&t) {
            return m;
        }
        if self.own_clones.is_none() {
            self.own_clones = Some(self.find_own_clones(o));
        }
        let m = self.own_clones.as_ref().and_then(|m| m.get(&d).copied());
        // `RegExp`'s too (#3883): its `lastIndex` sits in a `shared` cursor, which a field-by-field
        // copy would share with the original; its `clone()` is JavaScript's structured clone
        // (a fresh regex, `lastIndex` 0), and only reads strings (`clone_may_change`).
        let m = m.filter(|_| {
            self.is_regexp(t)
                || self
                    .uncopyable_in(t, false, true, &mut FxHashSet::default())
                    .is_some()
        });
        self.honoured_clones.insert(t, m);
        m
    }

    /// Does a base class of the class `t` declare a `clone()` (which `t` doesn't honour)?
    pub(super) fn inherits_clone(&mut self, t: TyId) -> bool {
        super::record::answer("inherits_clone", t, |o| self.find_inherits_clone(t, o))
    }

    fn find_inherits_clone(&mut self, t: TyId, o: Overview<'_>) -> bool {
        let TyKind::Adt(mut d, _) = self.kind(t) else {
            return false;
        };
        if self.own_clones.is_none() {
            self.own_clones = Some(self.find_own_clones(o));
        }
        while let Some(b) = self.adt_def(d).base {
            let TyKind::Adt(bd, _) = self.raw_kind(b).clone() else {
                return false;
            };
            if self
                .own_clones
                .as_ref()
                .is_some_and(|m| m.contains_key(&bd))
            {
                return true;
            }
            d = bd;
        }
        false
    }

    fn find_own_clones(&mut self, o: Overview<'_>) -> FxHashMap<DefId, DefId> {
        let mut out = FxHashMap::default();
        let hir = self.hir;
        for (i, def) in hir.all_defs(o).iter().enumerate() {
            let hir::Def::Fn(f) = def else { continue };
            let Some(TyKind::Adt(owner, args)) = f.self_ty.map(|t| self.raw_kind(t).clone()) else {
                continue;
            };
            let returns_self = matches!(self.raw_kind(f.ret), TyKind::Adt(r, _) if *r == owner);
            if !f.name.ends_with(".clone") || f.params.len() != 1 || f.is_async || !returns_self {
                continue;
            }
            // Its type may say that it throws where it doesn't (`throws never` too): can_throw/.
            let m = DefId(i as u32);
            let says = (f.throws).is_some_and(|e| !matches!(self.raw_kind(e), TyKind::Never));
            if !says || !self.instance_throws(m, &args) {
                out.insert(owner, m);
            }
        }
        out
    }
}

impl FnLower<'_, '_> {
    /// A borrow-ABI argument `v` (of type `ty`, still owned by the caller) for a spawned call:
    /// a copy for the task in a temporary of the enclosing scope when it can reach a counted
    /// object. The caller keeps its reference, so everything reachable is copied.
    pub(super) fn transfer_copy(&mut self, v: Operand, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        if self.dead() || !self.cx.root_transfers(ty) {
            return v;
        }
        let copy = self.thread_copy(v, ty);
        self.own_value(copy, ty)
    }

    /// A deep copy of `v` (concrete type `ty`) for another thread, in a fresh temporary; a
    /// panic when `ty` owns a resource that cannot be copied (module docs).
    pub(super) fn thread_copy(&mut self, v: Operand, ty: TyId) -> Operand {
        if self.cx.uncopyable(ty) {
            self.panic_uncopyable(ty);
            return v;
        }
        // One transfer: an object reached twice is copied once (std's transfer map).
        self.cx.note_transfer(ty);
        self.xfer_begin();
        let copy = match self.cx.kind(ty) {
            // Another reference to the env (always counted), which the transfer then copies
            // knowing its captures' types: a resource without `clone()` among them panics.
            TyKind::Closure(_) | TyKind::FnPtr { .. } => self.share_value(v, ty),
            _ => self.clone_value(v, ty),
        };
        let vt = self.cx.ty(ty);
        if vt == Ty::Unit {
            self.xfer_end();
            return copy;
        }
        // A copied closure still shares its captured variables' cells: transferring the fresh
        // copy gives it cells of its own.
        let t = Place::local(self.copy_to_temp(copy, vt));
        self.transfer_in_place(t.clone(), ty);
        self.xfer_end();
        Operand::Copy(t)
    }

    /// A deep copy of `v` (type `ty`) for the program: a `clone()`, and what it takes out of a `shared`
    /// or a frozen value (`const p = l[0]`). One that may hold a cycle is copied as a transfer copies
    /// it: an object reached twice once, a cycle as a cycle (#508). A function may have captured the
    /// object that holds it (an arrow in a class field, clone_ring.rs).
    pub(super) fn copy_value(&mut self, v: Operand, ty: TyId) -> Operand {
        match self.cx.may_cycle(ty) || self.cx.clone_rings(ty) {
            true => self.clone_keeping_identity(v, ty),
            false => self.clone_value(v, ty),
        }
    }

    /// A deep copy of `v` (type `ty`) that copies an object it reaches twice once, and a cycle
    /// as a cycle, like a transfer (std's transfer map): an async closure's captures, which
    /// each call (maybe on another task) gets a copy of.
    pub(super) fn clone_keeping_identity(&mut self, v: Operand, ty: TyId) -> Operand {
        if !self.cx.root_holds_counted(ty) {
            return self.clone_value(v, ty);
        }
        let fns = self.cx.reaches_fn(ty);
        self.xfer_begin_here(fns);
        let copy = self.clone_value(v, ty);
        self.xfer_end();
        copy
    }

    /// Panic: a value of `ty` that the program still shares would have to be copied for
    /// another task, but it owns a resource without `clone()` (module docs).
    pub(super) fn panic_uncopyable(&mut self, ty: TyId) {
        let why = self.uncopyable_why(ty);
        let name = self.cx.type_name(ty);
        self.panic_msg(&format!(
            "cannot copy a `{name}` for another thread (`spawn`, a channel, `shared(...)` or across a `Mutex.with` lock): other references to it are still in use, and {why}"
        ));
    }

    /// Panic: a function value that captured a `ty` (a resource without `clone()`) became
    /// callable from several threads at once (glue/many.rs).
    pub(super) fn panic_many_threads(&mut self, ty: TyId) {
        let why = self.uncopyable_why(ty);
        let name = self.cx.type_name(ty);
        self.panic_msg(&format!(
            "a function value that captured a `{name}` is shared between threads (`shared(...)`, a `Mutex`'s value, or an HTTP handler): each call would share the `{name}` from several threads at once, and {why}"
        ));
    }

    /// Why a value of `ty` cannot be deep-copied (`Cx::uncopyable_part`): `it owns …` or `it
    /// holds …`.
    pub(super) fn uncopyable_why(&mut self, ty: TyId) -> String {
        let part = match self.cx.uncopyable_part(ty) {
            Some(p) => p,
            None => self.cx.unshareable_part(ty).unwrap_or(ty),
        };
        let promise = matches!(self.cx.kind(part), TyKind::Promise(..));
        let pname = self.cx.type_name(part);
        match (part == ty, promise) {
            (_, true) => "it holds a promise, which cannot be copied".to_string(),
            // A `clone()` a base class declares is not one: it would return the base's type.
            (true, false) if self.cx.inherits_clone(ty) => {
                "it owns a resource ([Symbol.dispose]) without a clone() method of its own"
                    .to_string()
            }
            (true, false) => {
                "it owns a resource ([Symbol.dispose]) without a clone() method".to_string()
            }
            (false, false) => format!(
                "it holds a `{pname}`, which owns a resource ([Symbol.dispose]) without a clone() method"
            ),
        }
    }

    /// Stop the program with `msg` (a runtime panic).
    pub(super) fn panic_msg(&mut self, msg: &str) {
        let msg = self.panic_lit(msg);
        let at = self.operand_addr(msg, Ty::Agg(vir::STR_AGG));
        self.panic_call(at);
    }

    /// The owned value `v` of type `ty`, made safe to hand to another thread (module docs).
    pub(super) fn transfer_value(&mut self, v: Operand, ty: TyId) -> Operand {
        if self.dead() || !self.cx.root_transfers(ty) {
            return v;
        }
        let vt = self.cx.ty(ty);
        let t = Place::local(self.copy_to_temp(v, vt));
        let a = self.addr(t.clone());
        let f = self
            .cx
            .func_direct(Work::Glue(Glue::TransferRoot, ty), self.mode);
        // `v` is off the scopes (consumed or taken), so while the glue runs only this
        // temporary owns it: a transfer that panics (a weak collection in a captured
        // environment) leaves it to the call's cleanup pad, which drops it as far as it was
        // transferred (#2667). Taken back after: the caller owns the result.
        self.own_temp(t.local, ty);
        self.call(vir::Callee::Func(f), vec![a], None, false);
        self.take_temp(&t);
        Operand::Copy(t)
    }

    /// The value `v` of type `ty` a reader stores into the caller's container: in read mode,
    /// what the reader did not make itself (another's object, which read mode cannot tell from
    /// the store's and holds uncounted) becomes a copy, as a `read`'s result does, and what it
    /// made and alone holds moves (the transfer glue's rules in read mode). Outside read mode
    /// (checked code) it stays as it is.
    pub(super) fn reader_copy(&mut self, v: Operand, ty: TyId) -> Operand {
        if self.dead() || !self.cx.root_transfers(ty) || !self.cx.holds_counted(ty) {
            return v;
        }
        let vt = self.cx.ty(ty);
        let t = Place::local(self.copy_to_temp(v, vt));
        let a = self.addr(t.clone());
        let f = self
            .cx
            .func_direct(Work::Glue(Glue::TransferRoot, ty), super::LkMode::Read);
        self.lk_split(
            |_| {},
            |lw| lw.in_caller_frame(|lw| lw.call(vir::Callee::Func(f), vec![a], None, false)),
        );
        Operand::Copy(t)
    }

    /// Transfer the owned value at `p` (concrete type `ty`) in place as one transfer (the
    /// `TransferRoot` glue: an object it reaches twice is copied once).
    pub(super) fn transfer_root_in_place(&mut self, p: Place, ty: TyId) {
        if self.dead() || !self.cx.root_transfers(ty) {
            return;
        }
        let a = self.addr(p);
        let f = self
            .cx
            .func_direct(Work::Glue(Glue::TransferRoot, ty), self.mode);
        self.call(vir::Callee::Func(f), vec![a], None, false);
    }

    /// Transfer the owned value at `p` (concrete type `ty`) in place (glue/transfer.rs).
    pub(super) fn transfer_in_place(&mut self, p: Place, ty: TyId) {
        if !self.cx.transfers(ty) {
            return;
        }
        let a = self.addr(p);
        let f = self
            .cx
            .func_direct(Work::Glue(Glue::Transfer, ty), self.mode);
        self.call(vir::Callee::Func(f), vec![a], None, false);
    }
}
