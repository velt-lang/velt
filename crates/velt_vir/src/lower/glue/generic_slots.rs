//! Generic interface methods called on interface values (#943). The vtable slot of a generic
//! method (`wrap<T>(x: T): T[]`) holds the address of a second table, the slot's instantiation
//! table, with one entry per list of the method's own type arguments that a `Callee::Dyn` call
//! reaches. The lists are numbered per interface instance and slot (`I<A>`'s `wrap`) in the
//! order lowering meets them, so a call knows its entry's index as it is lowered; every table of
//! that slot (one per implementing type) holds the same lists at the same indexes. A list found
//! after a table was made is appended to it, and a table made later starts with every list known
//! by then: the statics are only emitted once every function is lowered, and the entries queue
//! the instances they call, which may reach more lists, until nothing new is found.

use rustc_hash::FxHashMap;

use velt_sema::hir::{DefId, TyId};

use crate::lower::record::{self, Said, Say as _};
use crate::lower::{Cx, FnLower, ThunkKind, Work};
use crate::vir::{Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Ty};

/// What the entries of an instantiation table call: method `.0` with its type arguments
/// before the slot's own, or the code of generic closure `.0` in the enclosing function's
/// instance `.1` (its own type parameters follow).
#[derive(Clone)]
pub(in crate::lower) enum Entry {
    Method(DefId, Vec<TyId>),
    Closure(DefId, Vec<TyId>),
}

/// The lists of type arguments of one generic slot of one interface instance, and the tables
/// that hold an entry for each.
#[derive(Default)]
pub(in crate::lower) struct GenericSlot {
    keys: Vec<Vec<TyId>>,
    index: FxHashMap<Vec<TyId>, u32>,
    tables: Vec<(StaticId, Entry)>,
}

/// A generic slot: the interface, its (concrete) type arguments and the slot.
pub(in crate::lower) type SlotKey = (DefId, Vec<TyId>, u32);

impl Cx<'_> {
    /// The lists of every slot so far, for the lowerings after this one (boxing/seed/lists.rs):
    /// in `velt dev` alone.
    pub(in crate::lower) fn slot_lists(&self) -> Vec<(SlotKey, Vec<Vec<TyId>>)> {
        let all = self.lay.generic_slots.iter().filter(|_| self.jit);
        let mut all: Vec<_> = all.map(|(k, g)| (k.clone(), g.keys.clone())).collect();
        all.sort_by_key(|((iface, args, slot), _)| {
            (iface.0, args.iter().map(|t| t.0).collect::<Vec<_>>(), *slot)
        });
        all
    }

    /// Starts with `lists`, before any table is made: each has an entry for all of them.
    pub(in crate::lower) fn take_slot_lists(&mut self, lists: Vec<(SlotKey, Vec<Vec<TyId>>)>) {
        for (key, lists) in lists {
            let g = self.lay.generic_slots.entry(key).or_default();
            for list in lists {
                if !g.index.contains_key(&list) {
                    g.index.insert(list.clone(), g.keys.len() as u32);
                    g.keys.push(list);
                }
            }
        }
    }

    /// The key of the lists of generic slot `key`: the instances of a generic function type whose
    /// method doesn't mention its arguments are one value (`Program::arg_free_generic_fns`).
    pub(in crate::lower) fn slot_key(&self, key: SlotKey) -> SlotKey {
        match self.hir.arg_free_generic_fns().contains(&key.0) {
            true => (key.0, vec![], key.2),
            false => key,
        }
    }

    /// The instantiation table of generic slot `key` in the table of `owner` (an impl and its
    /// concrete type, or a generic closure's impl and its instance), whose entries call
    /// `entry` (built once, then grown with the slot's lists).
    pub(in crate::lower) fn generic_slot_table(
        &mut self,
        key: SlotKey,
        owner: (u32, TyId),
        entry: Entry,
    ) -> StaticId {
        let key = self.slot_key(key);
        let memo = (owner.0, owner.1, key.2);
        record::named("slot", || {
            Said::List(vec![Said::Imp(memo.0), memo.1.say(), memo.2.say()])
        });
        if let Some(&s) = self.lay.slot_tables.get(&memo) {
            return s;
        }
        let _apart = record::apart();
        // Never empty, for the backends: a slot no call reaches has one null entry.
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            relocs: vec![],
            mutable: None,
            ..Default::default()
        });
        let id = StaticId(self.statics.len() as u32 - 1);
        self.lay.slot_tables.insert(memo, id);
        let keys = self
            .lay
            .generic_slots
            .entry(key.clone())
            .or_default()
            .keys
            .clone();
        for k in &keys {
            self.push_slot_entry(&key, id, &entry, k);
        }
        let g = self.lay.generic_slots.entry(key).or_default();
        g.tables.push((id, entry));
        id
    }

    /// The index of type arguments `margs` in the tables of generic slot `key`, added to every
    /// table of the slot when new.
    ///
    /// Contract (`docs/internals/contracts/hir_encodings.md`, "Generic function values"): a list
    /// enters a table only from a `Callee::Dyn` call, at that call's type arguments, which sema's
    /// local-async check relies on. A call through `any` adds none (#924): implementing one must
    /// change `velt_sema`'s `local_async::generic_closures` too.
    pub(in crate::lower) fn generic_slot_index(&mut self, key: SlotKey, margs: Vec<TyId>) -> u32 {
        debug_assert!(
            self.dyn_call_lookup,
            "ICE: a generic slot's type arguments added outside a `Callee::Dyn` call"
        );
        let key = self.slot_key(key);
        let of = |k: &SlotKey| Said::List(vec![k.0.say(), k.1.say(), k.2.say(), margs.say()]);
        let g = self.lay.generic_slots.entry(key.clone()).or_default();
        // The lists are numbered as the program calls the slot with them.
        if let Some(&i) = g.index.get(&margs) {
            record::asked("generic_slot", || of(&key), || i.say());
            return i;
        }
        let i = g.keys.len() as u32;
        record::asked("generic_slot", || of(&key), || i.say());
        let _apart = record::apart();
        g.keys.push(margs.clone());
        g.index.insert(margs.clone(), i);
        let tables = g.tables.clone();
        for (id, entry) in tables {
            self.push_slot_entry(&key, id, &entry, &margs);
        }
        i
    }

    /// Appends the entry of `entry` at the slot's own type arguments `margs` to table `id`.
    fn push_slot_entry(&mut self, key: &SlotKey, id: StaticId, entry: &Entry, margs: &[TyId]) {
        let (Entry::Method(def, targs) | Entry::Closure(def, targs)) = entry;
        let all = [targs.as_slice(), margs].concat();
        let adds = self.entry_adds_errors(key, *def);
        if adds.is_none() {
            self.entry_meets(key, (*def, &all));
        }
        let f = match (entry, adds) {
            (Entry::Closure(..), adds) => {
                self.func(Work::Thunk(ThunkKind::BoxedClosure(adds), *def, all))
            }
            (Entry::Method(..), None) => self.self_entry(*def, all),
            (Entry::Method(..), Some(e)) => {
                self.func(Work::Thunk(ThunkKind::SelfThrows(e), *def, all))
            }
        };
        self.note_iface_entry(key.clone(), margs, f, None);
        let data = &mut self.statics[id.0 as usize];
        let at = 8 * data.relocs.len();
        data.bytes.resize(data.bytes.len().max(at + 8), 0);
        data.relocs.push((at as u32, Const::Func(f)));
    }

    /// The interface arguments of impl `index` for concrete `ty`.
    pub(in crate::lower) fn impl_iface_args(&mut self, index: u32, ty: TyId) -> Vec<TyId> {
        let iargs = self.hir.imp(index).iface_args.clone();
        let Some((_, targs)) = self.implementor(index, ty) else {
            crate::lower::ice("impl does not match its type");
        };
        iargs.iter().map(|&a| self.subst(a, &targs)).collect()
    }
}

impl FnLower<'_, '_> {
    /// The entry for type arguments `margs` of generic slot `slot` of `iface<iargs>`, in the
    /// table at `vtable`.
    pub(in crate::lower) fn dispatch_generic(
        &mut self,
        vtable: Operand,
        (iface, iargs, slot): SlotKey,
        margs: Vec<TyId>,
    ) -> Operand {
        self.cx.dyn_call_lookup = true;
        let k = self.cx.generic_slot_index((iface, iargs, slot), margs);
        self.cx.dyn_call_lookup = false;
        let table = self.dispatch(vtable, slot as i128);
        let off = crate::lower::cint(8 * k as i128, Ty::U64);
        let p = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(crate::vir::BinOp::PtrAdd, table, off),
        );
        let pp = self.operand_place(p, Ty::Ptr);
        let entry = Place {
            local: pp.local,
            proj: [Proj::Deref(Ty::Ptr)].into(),
        };
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(entry)))
    }
}
