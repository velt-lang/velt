//! Vtables as read-only tables of function addresses (static data with relocations). Slot `k`
//! lives at byte offset `8 * (k + 10)`: the ten negative slots are the class id of the concrete
//! type (a `u64`, not an address: 0 for types that are not classes; class_test.rs), its display (the
//! address of its class's list of ancestor ids, class_ids.rs; an empty one for other types), a `struct`
//! value's content equality and hash in its interface tables (`BitsEq` / `BitsHash`, #641: two
//! interface values of one struct type compare by content, generic structs included), the transfer
//! to another thread, the class name (a static string, class tables only; in the table of an interface whose
//! values are converted to `any`, the `any` table of the concrete type: lower/any.rs) and share / format /
//! clone / drop of the concrete value (glue/mod.rs `SLOT_*`; share only in interface tables),
//! then the class's virtual methods
//! (`AdtDef::vtable`) or the interface's methods. A virtual/interface call loads the entry and calls it: no
//! dispatcher call in between.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::{
    Glue, SLOT_CLONE, SLOT_DROP, SLOT_FORMAT, SLOT_NAME, SLOT_SHARE, SLOT_TO_STRING, SLOT_TRANSFER,
};
use crate::lower::record::{self, Say as _};
use crate::lower::weak_object::WeakSlot;
use crate::lower::{cint, ice, Cx, FnLower, ThunkKind, Work};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Ty};

/// Number of negative slots in front of slot 0 (std/lang/hooks/fn_props_core.velt counts them too).
pub(in crate::lower) const HIDDEN: i128 = 10;

/// The class id of the concrete type, at byte 0 (an integer, so not a relocation).
pub(super) const SLOT_CLASS_ID: i128 = -10;

/// The display of the concrete type's class (`Cx::display_of`, class_test.rs `display_test`).
pub(super) const SLOT_DISPLAY: i128 = -9;

/// The byte offset of `SLOT_DISPLAY`.
pub(in crate::lower) const DISPLAY_OFFSET: i128 = 8 * (SLOT_DISPLAY + HIDDEN);

/// A `struct` value's `Glue::BitsEq` (`DataBitsEq` of a counted one) and `Glue::DataBitsHash`, in its
/// interface tables (#641; 0 in every other table): same.rs `dyn_values_same`, glue/eq.rs `dyn_value_hash`.
pub(in crate::lower) const SLOT_VALUE_EQ: i128 = -8;
pub(in crate::lower) const SLOT_VALUE_HASH: i128 = -7;

/// A class's own trace glue (`Glue::ObjTrace`), in its class table only, which never holds
/// `SLOT_VALUE_EQ` (glue/trace_dyn.rs): in a program with weak references, for a class that
/// refers to something the trace glue visits; 0 otherwise. For a class the cycle collector tracks,
/// its descriptor (glue/cycle_desc.rs), whose first word is that glue.
pub(in crate::lower) const SLOT_TRACE: i128 = -8;

/// A class's `Glue::ObjDropDisposed`, in its class table only, which never holds
/// `SLOT_VALUE_HASH`: for a class with a `[Symbol.dispose]()` hook that a `using` cleanup
/// disposes of as one of its bases (glue/drop.rs `drop_disposed`); 0 otherwise.
pub(in crate::lower) const SLOT_DROP_DISPOSED: i128 = -7;

/// A class's `Glue::AskLast`, in the class table of one whose objects may last
/// (module_state/lasting_class.rs), which has no dispose hook; 0 until something dispatches it (demand.rs).
pub(in crate::lower) const SLOT_ASK_LAST: i128 = -7;

/// Memo key of a vtable: the class itself, or `Program::impls[i]` for a concrete type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::lower) enum VtableKey {
    Class(TyId),
    /// A class's table for an object whose dispose hook ran and kept it (glue/dispose_keeps.rs):
    /// `Class`'s, its drop the one without the hook.
    Disposed(TyId),
    Impl(u32, TyId),
    /// `Program::impls[i]` for a generic closure (its `ty` is the closure's type), with the
    /// enclosing function's type arguments as a tuple type (glue/generic_slots.rs).
    Closure(u32, TyId),
    /// The `any` table of such a closure's value (lower/any.rs), per instance: the one of its
    /// type, with the address of the closure's table and the id of the interface value type
    /// it was made as (`SLOT_GENERIC_TABLE`, `SLOT_GENERIC_TYPE`), so `u as G` gets it back.
    ClosureAny(u32, TyId),
    /// The table of an interface value, of any interface, that holds a view of a nothing
    /// (lower/view_options.rs), with the glue of this class, which may be a proxy. It has no
    /// methods: a call through an interface tests for the view first. The slots where a table has
    /// its methods and the tables of the interfaces its values convert to hold this table itself.
    Nothing(TyId),
}

/// Slots of a generic closure's `any` table (`VtableKey::ClosureAny`). Every `any` table of a
/// function type is this long, the second slot 0 when it is no generic closure's.
pub(in crate::lower) const SLOT_GENERIC_TABLE: i128 = 16;
pub(in crate::lower) const SLOT_GENERIC_TYPE: i128 = 17;

impl Cx<'_> {
    /// Type args of method `m` when called on an object of concrete class `cls`: the args of
    /// the class in `cls`'s base chain that defines `m`.
    pub(in crate::lower) fn method_targs(&mut self, m: DefId, cls: TyId) -> Vec<TyId> {
        let owner = match self.fn_def(m).self_ty.map(|t| self.kind(t)) {
            Some(TyKind::Adt(d, _)) => d,
            _ => ice("method without a struct/class receiver"),
        };
        let mut cur = cls;
        loop {
            let TyKind::Adt(d, args) = self.kind(cur) else {
                ice("class chain")
            };
            if d == owner {
                return args;
            }
            match self.adt_def(d).base {
                Some(b) => cur = self.subst(b, &args),
                None => ice("virtual method not found in the class chain"),
            }
        }
    }

    /// The address of the `any` table of `ty`, for code that only compares a value's descriptor with
    /// it (`v as View`). Where no value of the type itself is held as `any` the program has no such
    /// table, only an empty static no descriptor is, and none of the functions its slots hold.
    pub(in crate::lower) fn table_mark(&mut self, ty: TyId) -> StaticId {
        let key = VtableKey::Impl(self.hir.any_impl().unwrap_or(0), ty);
        let own = match self.kind(ty) {
            TyKind::Adt(d, _) => !velt_common::std_modules::is_std(&self.adt_def(d).name),
            // A view of a number array can compare the byte descriptor without ever
            // putting bytes into an `any`. Leave its methods out until a box needs them.
            TyKind::Array(_) => self.types.is_byte_array(ty),
            _ => false,
        };
        // A later `velt dev` version may hold one.
        if !own || self.glue_slots.keep_all {
            return self.vtable_compared(key);
        }
        record::named("table mark", || ty.say());
        // Its objects are counted where the ones held as `any` are, as the table's glue has them.
        let any = self.any_ty();
        self.note_dyn_identity(any, ty);
        match self.lay.vtables.get(&key) {
            Some(&s) => s,
            None => self.mark_of(ty),
        }
    }

    /// The table for `key` (built once). The `any` table of a class of the program, or of an object
    /// type of its whose values are boxes, of which the pass has allocated none yet is its mark
    /// ([`Self::table_mark`]), and becomes the table where one is allocated ([`Self::note_made`]):
    /// a value of a type nobody makes is in no `any`.
    pub(in crate::lower) fn vtable(&mut self, key: VtableKey) -> StaticId {
        if let VtableKey::Impl(index, ty) = key {
            if self.is_any_impl(index) {
                if self.unmade(ty) && !self.lay.vtables.contains_key(&key) {
                    self.note_table(key);
                    record::named("table", || key.say());
                    self.lay.unmade_held.insert(ty);
                    return self.mark_of(ty);
                }
                // The table's to tell, as it was for the mark until the type was made: whoever
                // names the table in another program comes by here.
                let _apart = record::apart();
                self.note_dyn_held(ty);
            }
        }
        self.vtable_compared(key)
    }

    /// Is `ty` a class of the program that no code lowered so far in this pass allocates an object
    /// of, nor of a class that extends it, or an object type of its whose values are boxes, none
    /// of which was allocated? (One stored in place is made wherever its fields are written.)
    /// Std's objects are also made by code that is not lowered with the program, a type of C's by
    /// C, and a later `velt dev` version may make one of any type.
    pub(in crate::lower) fn unmade(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(ty) else {
            return false;
        };
        let def = self.adt_def(d);
        let own = !def.c_type && !velt_common::std_modules::is_std(&def.name);
        own && (self.is_class(ty) || self.boxed(ty))
            && !self.glue_slots.keep_all
            && !self.lay.made.contains(&ty)
            && !self.lay.made_defs.contains(&d)
            && !self.mentions_ph(ty)
    }

    /// Code allocates an object of class `ty`, or the box of one of object type `ty`: the `any`
    /// tables that were asked for of it and of its bases, which a value of each may now be held
    /// with, are built.
    pub(in crate::lower) fn note_made(&mut self, ty: TyId) {
        if self.lay.made.contains(&ty) || !matches!(self.kind(ty), TyKind::Adt(..)) {
            return;
        }
        let Some(any) = self.hir.any_impl() else {
            return;
        };
        // What building them asks and tells is not the allocating function's.
        let _apart = record::apart();
        // Shared code allocates one for each type it stands for.
        let shared = self.mentions_ph(ty);
        for c in self.self_and_bases(ty) {
            self.lay.made.insert(c);
            let TyKind::Adt(d, _) = self.kind(c) else {
                continue;
            };
            if shared && self.lay.made_defs.insert(d) {
                let mut held: Vec<TyId> = (self.lay.unmade_held.iter().copied())
                    .filter(|&h| matches!(self.kind(h), TyKind::Adt(hd, _) if hd == d))
                    .collect();
                held.sort();
                for h in held {
                    self.lay.unmade_held.remove(&h);
                    self.vtable(VtableKey::Impl(any, h));
                }
            }
            if self.lay.unmade_held.remove(&c) {
                self.vtable(VtableKey::Impl(any, c));
            }
        }
    }

    /// The empty static that stands for the `any` table of `ty` until that is built.
    fn mark_of(&mut self, ty: TyId) -> StaticId {
        if let Some(&s) = self.lay.marks.get(&ty) {
            return s;
        }
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            ..Default::default()
        });
        let id = StaticId(self.statics.len() as u32 - 1);
        self.lay.marks.insert(ty, id);
        id
    }

    /// [`Self::vtable`] for code that only compares a value's descriptor with it (`x as any[]`),
    /// which makes no dynamic value hold one.
    pub(in crate::lower) fn vtable_compared(&mut self, key: VtableKey) -> StaticId {
        self.note_table(key);
        record::named("table", || key.say());
        if let Some(&s) = self.lay.vtables.get(&key) {
            return s;
        }
        let _apart = record::apart();
        if let VtableKey::ClosureAny(index, inst) = key {
            return self.closure_any_table(index, inst);
        }
        // The tables of the interfaces an implementation's values convert to (lower/upcast.rs),
        // filled in once this table is registered: two interfaces may convert to each other.
        let mut targets: Vec<(i128, VtableKey)> = vec![];
        let (mut entries, id) = match key {
            VtableKey::Class(cls) => {
                self.note_vtable_type(cls);
                if let Some(slot) = self.disposed_link(cls) {
                    targets.push((slot, VtableKey::Disposed(cls)));
                }
                (self.class_entries(cls), self.class_id_word(cls, false))
            }
            VtableKey::Disposed(cls) => {
                if let Some(slot) = self.disposed_link(cls) {
                    targets.push((slot, VtableKey::Disposed(cls)));
                }
                let mut entries = self.class_entries(cls);
                let f = self.func(Work::Glue(Glue::ObjDropDisposed, cls));
                for e in entries.iter_mut().filter(|e| e.0 == SLOT_DROP) {
                    e.1 = Const::Func(f);
                }
                (entries, self.class_id_word(cls, false))
            }
            VtableKey::Impl(index, ty) => {
                self.note_vtable_type(ty);
                if !self.is_any_impl(index) {
                    self.note_iface_impl(self.hir.imp(index).iface, index, ty);
                }
                let mut entries = self.impl_entries(index, ty);
                if let Some(js) = self.hir.upcast_impls().get(&index).cloned() {
                    let iface = self.hir.imp(index).iface;
                    let n = self.upcast_base(iface);
                    for (k, j) in js.into_iter().enumerate() {
                        targets.push((n + k as i128, VtableKey::Impl(j, ty)));
                    }
                }
                let mut id = self.class_id_word(ty, true);
                if self.value_struct(ty) {
                    // They are called with the data pointers: a counted one's is its box, whose
                    // address the glue would take (same.rs `data_bits_eq`).
                    let eq = match self.boxed(ty) {
                        true => Glue::DataBitsEq,
                        false => Glue::BitsEq,
                    };
                    let eq = self.func(Work::Glue(eq, ty));
                    let hash = self.func(Work::Glue(Glue::DataBitsHash, ty));
                    entries.push((SLOT_VALUE_EQ, Const::Func(eq)));
                    entries.push((SLOT_VALUE_HASH, Const::Func(hash)));
                }
                if self.is_adapter(ty) {
                    id = crate::lower::adapters::ASK_INNER;
                }
                if self.is_any_impl(index) {
                    self.note_dyn_type(ty);
                    entries.extend(self.any_entries(ty));
                    // A function value (closure/fn_wrappers.rs).
                    if let Some(f) = self.fn_value_id(ty) {
                        id = f;
                    }
                    if matches!(self.kind(ty), TyKind::Array(_) | TyKind::Tuple(_)) {
                        // `Array.isArray` (any_set_site.rs).
                        id = super::super::any_set_site::ARRAY_ID;
                    }
                    if matches!(self.kind(ty), TyKind::Promise(..)) {
                        // `await` of an `any` (any_await.rs).
                        id = super::super::any_await::PROMISE_ID;
                    }
                } else if let Some(t) = self.any_table_entry(index, ty) {
                    // The name slot, unused in interface tables (crate::lower::any).
                    entries.push((SLOT_NAME, t));
                }
                (entries, id)
            }
            VtableKey::Closure(index, targs) => {
                let imp = self.hir.imp(index);
                let (iface, ty) = (imp.iface, imp.ty);
                self.note_iface_impl(iface, index, ty);
                (self.closure_entries(index, ty, targs), 0)
            }
            VtableKey::ClosureAny(..) => unreachable!("ICE: made by closure_any_table"),
            VtableKey::Nothing(ty) => {
                self.note_vtable_type(ty);
                targets.extend((0..self.iface_slots()).map(|k| (k, key)));
                (self.nothing_entries(ty), self.class_id_word(ty, true))
            }
        };
        // Every table has a display, which an `instanceof` test reads (class_test.rs).
        let display = match key {
            VtableKey::Class(t) | VtableKey::Disposed(t) | VtableKey::Nothing(t) => {
                self.display_of(t, false)
            }
            VtableKey::Impl(index, t) => self.display_of(t, self.is_any_impl(index)),
            _ => self.empty_display(),
        };
        entries.push((SLOT_DISPLAY, Const::Static(display)));
        let tag = match key {
            VtableKey::Impl(index, ty) if self.is_any_impl(index) => Some(self.any_tag(ty)),
            _ => None,
        };
        let slots = entries
            .iter()
            .map(|e| e.0)
            .chain(targets.iter().map(|t| t.0));
        let n = slots.map(|s| s + HIDDEN + 1).max().unwrap_or(0);
        let n = match tag {
            // A function's, in a program holding generic closures as `unknown`: as long as a
            // generic closure's (`VtableKey::ClosureAny`).
            Some(super::super::any::TAG_FUNCTION) if self.boxing.generic_any.get() => {
                n.max(SLOT_GENERIC_TYPE + HIDDEN + 1)
            }
            Some(_) => n.max(super::super::any::SLOT_TAG + HIDDEN + 1),
            None => n,
        };
        // The slot of the accessors, null in a table without them (any_receiver.rs).
        let any = tag.is_some() || matches!(key, VtableKey::Nothing(_));
        let n = match any && self.asks_accessors() {
            true => n.max(super::super::any_receiver::SLOT_LENGTHS + HIDDEN + 1),
            false => n,
        };
        // The weak slot of every `any` table when `object` is a weak key, or when a cycle collection
        // looks into dynamic values (weak_object.rs).
        let weak = match key {
            VtableKey::Impl(index, ty)
                if self.is_any_impl(index) && (self.weak_object() || self.traces_any()) =>
            {
                Some(self.weak_slot(ty))
            }
            _ => None,
        };
        let slot_weak = super::super::weak_object::SLOT_WEAK;
        let n = match weak {
            Some(_) => n.max(slot_weak + HIDDEN + 1),
            None => n,
        };
        if let Some(WeakSlot::Trace(f)) = &weak {
            entries.push((slot_weak, f.clone()));
        }
        let relocs = entries
            .into_iter()
            .map(|(slot, c)| ((8 * (slot + HIDDEN)) as u32, c))
            .collect();
        let mut bytes = vec![0; 8 * n as usize];
        let at = (8 * (SLOT_CLASS_ID + HIDDEN)) as usize;
        bytes[at..at + 8].copy_from_slice(&id.to_le_bytes());
        if let (Some(tag), VtableKey::Impl(_, ty)) = (tag, key) {
            let at = (8 * (super::super::any::SLOT_TAG + HIDDEN)) as usize;
            let word = tag | self.any_tag_extra(ty);
            bytes[at..at + 8].copy_from_slice(&word.to_le_bytes());
        }
        if let (Some(_), VtableKey::Impl(_, ty), true) = (tag, key, self.asks_accessors()) {
            let at = (8 * (super::super::any_receiver::SLOT_LENGTHS + HIDDEN)) as usize;
            bytes[at..at + 8].copy_from_slice(&self.accessor_lengths(ty).to_le_bytes());
        }
        let word = match weak {
            Some(WeakSlot::Opaque) => 1u64,
            Some(WeakSlot::Table) => 2,
            _ => 0,
        };
        if word != 0 {
            let at = (8 * (slot_weak + HIDDEN)) as usize;
            bytes[at..at + 8].copy_from_slice(&word.to_le_bytes());
        }
        let table = StaticData {
            bytes,
            align: 8,
            relocs,
            mutable: None,
            ..Default::default()
        };
        let marked = match key {
            VtableKey::Impl(index, ty) if self.is_any_impl(index) => self.lay.marks.remove(&ty),
            _ => None,
        };
        let id = match marked {
            Some(id) => {
                self.statics[id.0 as usize] = table;
                id
            }
            None => {
                self.statics.push(table);
                StaticId(self.statics.len() as u32 - 1)
            }
        };
        self.lay.vtables.insert(key, id);
        match key {
            VtableKey::Class(cls) | VtableKey::Disposed(cls) => {
                self.note_class_table(id, cls);
                self.defer_class_glue(id, cls);
            }
            VtableKey::Impl(index, ty) => self.defer_iface_glue(id, index, ty),
            _ => {}
        }
        // Its `any` table, made with its entries, points back at it.
        if let VtableKey::Closure(index, inst) = key {
            if let Some(&a) = self.lay.vtables.get(&VtableKey::ClosureAny(index, inst)) {
                let at = (8 * (SLOT_GENERIC_TABLE + HIDDEN)) as u32;
                self.statics[a.0 as usize]
                    .relocs
                    .push((at, Const::Static(id)));
            }
        }
        for (slot, target) in targets {
            self.note_conversion(key, target);
            let t = self.vtable(target);
            let at = (8 * (slot + HIDDEN)) as u32;
            self.statics[id.0 as usize]
                .relocs
                .push((at, Const::Static(t)));
        }
        id
    }

    /// `Cx::disposed_link_slot` of class type `cls`.
    pub(in crate::lower) fn disposed_link(&self, cls: TyId) -> Option<i128> {
        match self.kind(cls) {
            TyKind::Adt(d, _) => self.disposed_link_slot(d),
            _ => None,
        }
    }

    /// Has class `d` a base class without a `toString()`, whose `String(x)` may dispatch to
    /// `d`'s (`SLOT_TO_STRING`)?
    fn base_without_to_string(&self, d: DefId) -> bool {
        let mut cur = self.adt_def(d).base;
        for _ in 0..64 {
            let Some(TyKind::Adt(b, _)) = cur.map(|t| self.kind(t)) else {
                return false;
            };
            if self.adt_def(b).to_string.is_none() {
                return true;
            }
            cur = self.adt_def(b).base;
        }
        false
    }

    fn class_entries(&mut self, cls: TyId) -> Vec<(i128, Const)> {
        let TyKind::Adt(d, _) = self.kind(cls) else {
            ice("vtable of a non-class type")
        };
        self.overrides_meet(cls);
        let mut entries = vec![];
        for (slot, &m) in self.adt_def(d).vtable.iter().enumerate() {
            let targs = self.method_targs(m, cls);
            let entry = self.class_slot_entry((d, slot as u32), (m, targs));
            self.note_class_entry(cls, slot as u32, entry);
            entries.push((slot as i128, entry));
        }
        entries.push((SLOT_DROP, self.func(Work::Glue(Glue::ObjDrop, cls))));
        if self.dispose_of(d).is_some() {
            let f = self.func(Work::Glue(Glue::ObjDropDisposed, cls));
            entries.push((SLOT_DROP_DISPOSED, f));
        }
        // The rest wait for something that dispatches them (demand.rs).
        for (slot, glue) in super::demand::CLASS_ON_DEMAND {
            if self.class_glue_now(slot, cls) {
                entries.push((slot, self.func(Work::Glue(glue, cls))));
            }
        }
        // `String(x)` of a base class without a `toString()` calls this class's, and a `+` of a
        // base class without a `valueOf()` this class's `valueOf()` (#4494).
        let to_string = self.adt_def(d).to_string.is_some() && self.base_without_to_string(d);
        if to_string || self.value_of_below_base(d, cls) {
            let f = self.func(Work::Glue(Glue::ObjToString, cls));
            entries.push((SLOT_TO_STRING, f));
        }
        let tracked = self.tracked_class(cls);
        let traces = self.weak_graph() || self.collects_cycles() || self.traces_closures();
        if !tracked && traces && self.exact_refers(cls) {
            entries.push((SLOT_TRACE, self.func(Work::Glue(Glue::ObjTrace, cls))));
        }
        // What the report of an uncaught error shows (entry.rs): a standard library class stands for
        // the error Node throws.
        let name = (self.std_error_class(d)).unwrap_or_else(|| self.type_name(cls));
        let mut entries: Vec<(i128, Const)> = entries
            .into_iter()
            .map(|(slot, f)| (slot, Const::Func(f)))
            .collect();
        entries.push((SLOT_NAME, Const::Static(self.static_str_object(&name))));
        if tracked {
            entries.push((SLOT_TRACE, Const::Static(self.cycle_desc(cls))));
        }
        entries
    }

    /// The table of generic closure `ty` implementing a generic function type through impl
    /// `index`, in the enclosing function's instance `targs` (a tuple type): the instantiation
    /// table of its one method and the glue of the closure value the interface value boxes.
    fn closure_entries(&mut self, index: u32, ty: TyId, inst: TyId) -> Vec<(i128, Const)> {
        let TyKind::Tuple(targs) = self.kind(inst) else {
            ice("closure table without its type arguments")
        };
        let imp = self.hir.imp(index);
        let (iface, iargs, def) = (imp.iface, imp.iface_args.clone(), imp.methods[0]);
        let iargs: Vec<TyId> = iargs.iter().map(|&a| self.subst(a, &targs)).collect();
        let t = self.generic_slot_table(
            (iface, iargs, 0),
            (index, inst),
            super::generic_slots::Entry::Closure(def, targs),
        );
        let mut entries = vec![(0, Const::Static(t))];
        // Held as `unknown`, the boxed closure's `any` table of this instance (lower/any.rs):
        // `typeof` is `"function"`, and `as` gets this table back.
        if self.any_table_entry(index, ty).is_some() {
            let t = self.vtable(VtableKey::ClosureAny(index, inst));
            entries.push((SLOT_NAME, Const::Static(t)));
        }
        for (slot, g) in [
            (SLOT_DROP, Glue::DynDrop),
            (SLOT_CLONE, Glue::DynClone),
            (SLOT_FORMAT, Glue::DynFormat),
            (SLOT_SHARE, Glue::DynShare),
            (SLOT_TRANSFER, Glue::DynTransfer),
        ] {
            entries.push((slot, Const::Func(self.func(Work::Glue(g, ty)))));
        }
        entries
    }

    /// `VtableKey::ClosureAny(index, inst)`: a copy of the `any` table of the closure's type
    /// with the id of the interface value type in `SLOT_GENERIC_TYPE` (the closure's own table
    /// goes into `SLOT_GENERIC_TABLE` once it is registered: `vtable`).
    fn closure_any_table(&mut self, index: u32, inst: TyId) -> StaticId {
        self.facts.generic_any.set();
        let imp = self.hir.imp(index);
        let (ty, iface, iargs) = (imp.ty, imp.iface, imp.iface_args.clone());
        let any = self.hir.any_impl().unwrap_or(0);
        let base = self.vtable(VtableKey::Impl(any, ty));
        let mut data = self.statics[base.0 as usize].clone();
        let TyKind::Tuple(targs) = self.kind(inst) else {
            ice("closure table without its type arguments")
        };
        let iargs: Vec<TyId> = iargs.iter().map(|&a| self.subst(a, &targs)).collect();
        let key = crate::lower::fresh_fns::FnKey::Generic(iface, iargs.clone());
        self.facts.generic_any_keys.insert(key);
        let dyn_ty = self.intern(TyKind::Dyn(iface, iargs));
        let at = (8 * (SLOT_GENERIC_TYPE + HIDDEN)) as usize;
        data.bytes.resize(data.bytes.len().max(at + 8), 0);
        let key = self.number_of(crate::lower::program::Numbered::Type, dyn_ty.0);
        data.bytes[at..at + 8].copy_from_slice(&(key as u64).to_le_bytes());
        self.statics.push(data);
        let id = StaticId(self.statics.len() as u32 - 1);
        // The copy has the entries the `any` table has now; one demanded later reaches both.
        self.defer_iface_glue(id, any, ty);
        self.lay
            .vtables
            .insert(VtableKey::ClosureAny(index, inst), id);
        if let Some(&t) = self.lay.vtables.get(&VtableKey::Closure(index, inst)) {
            let at = (8 * (SLOT_GENERIC_TABLE + HIDDEN)) as u32;
            self.statics[id.0 as usize]
                .relocs
                .push((at, Const::Static(t)));
        }
        id
    }

    /// Does the program call generic method `slot` of impl `index`'s interface with type
    /// arguments of its own (`Program::generic_dyn_methods`)?
    fn generic_called(&self, index: u32, slot: u32) -> bool {
        let iface = self.hir.imp(index).iface;
        let hir::Def::Interface(i) = self.hir.def(iface) else {
            return false;
        };
        (i.methods.get(slot as usize))
            .is_some_and(|m| self.hir.generic_dyn_methods().contains(&m.name))
    }

    /// The most slots the table of an interface has: its methods, and the tables of the
    /// interfaces its values convert to.
    pub(in crate::lower) fn iface_slots(&self) -> i128 {
        record::answer("iface_slots", (), |o| {
            let upcasts = self.hir.upcast_impls();
            (self.hir.all_impls(o).iter().enumerate())
                .map(|(i, imp)| {
                    let to = upcasts.get(&(i as u32)).map_or(0, |js| js.len());
                    (imp.methods.len() + to) as i128
                })
                .max()
                .unwrap_or(0)
        })
    }

    /// The entries of `VtableKey::Nothing`: the glue of `ty`.
    fn nothing_entries(&mut self, ty: TyId) -> Vec<(i128, Const)> {
        let mut glue = vec![
            (SLOT_DROP, Glue::DynDrop),
            (SLOT_CLONE, Glue::DynClone),
            (SLOT_SHARE, Glue::DynShare),
            (SLOT_TRANSFER, Glue::DynTransfer),
        ];
        // As for a class's table: the glue may need hooks that a program without it lacks.
        if self.format_demanded() {
            glue.push((SLOT_FORMAT, Glue::DynFormat));
        }
        let mut entries: Vec<(i128, Const)> = (glue.into_iter())
            .map(|(slot, g)| (slot, Const::Func(self.func(Work::Glue(g, ty)))))
            .collect();
        if let Some(any) = self.hir.any_impl() {
            let t = self.vtable(VtableKey::Impl(any, ty));
            entries.push((SLOT_NAME, Const::Static(t)));
        }
        entries
    }

    fn impl_entries(&mut self, index: u32, ty: TyId) -> Vec<(i128, Const)> {
        let n = self.hir.imp(index).methods.len();
        let mut entries = vec![];
        let mut tables = vec![];
        for slot in 0..n {
            let (m, targs) = self.impl_method(index, ty, slot as u32);
            // A generic method's entry is its instantiation table (generic_slots.rs), when the
            // program calls it through a table at all.
            if self.fn_def(m).generics as usize > targs.len() {
                if self.generic_called(index, slot as u32) {
                    tables.push((slot, m, targs));
                }
                continue;
            }
            let iface = self.hir.imp(index).iface;
            let key = (iface, self.impl_iface_args(index, ty), slot as u32);
            if let Some(e) = self.slot_adds_errors(index, slot as u32, m, ty) {
                let f = self.func(Work::Thunk(ThunkKind::SelfThrows(e), m, targs));
                self.note_iface_entry(key, &[], f, Some(VtableKey::Impl(index, ty)));
                entries.push((slot as i128, f));
                continue;
            }
            self.slot_meets(index, slot as u32, (m, &targs), ty);
            let f = self.self_entry(m, targs);
            self.note_iface_entry(key, &[], f, Some(VtableKey::Impl(index, ty)));
            entries.push((slot as i128, f));
        }
        entries.push((SLOT_DROP, self.func(Work::Glue(Glue::DynDrop, ty))));
        // Clone, format, share and transfer once something dispatches them (demand.rs).
        for (slot, g) in super::demand::ON_DEMAND {
            if self.iface_glue_now(index, slot) {
                entries.push((slot, self.func(Work::Glue(g, ty))));
            }
        }
        let mut entries: Vec<(i128, Const)> = entries
            .into_iter()
            .map(|(slot, f)| (slot, Const::Func(f)))
            .collect();
        for (slot, m, targs) in tables {
            let key = (
                self.hir.imp(index).iface,
                self.impl_iface_args(index, ty),
                slot as u32,
            );
            let entry = super::generic_slots::Entry::Method(m, targs);
            let t = self.generic_slot_table(key, (index, ty), entry);
            entries.push((slot as i128, Const::Static(t)));
        }
        entries
    }
}

impl FnLower<'_, '_> {
    /// The address of the `any` table of `ty` as a `Ptr` operand, for code that only compares a value's
    /// descriptor with it ([`Cx::table_mark`]).
    pub(in crate::lower) fn table_mark_addr(&mut self, ty: TyId) -> Operand {
        Operand::Const(Const::Static(self.cx.table_mark(ty)), Ty::Ptr)
    }

    /// Address of a vtable as a `Ptr` operand.
    pub(in crate::lower) fn vtable_addr(&mut self, key: VtableKey) -> Operand {
        Operand::Const(Const::Static(self.cx.vtable(key)), Ty::Ptr)
    }

    /// Load the entry point of `slot` from the table at `vtable`.
    pub(in crate::lower) fn dispatch(&mut self, vtable: Operand, slot: i128) -> Operand {
        let off = cint(8 * (slot + HIDDEN), Ty::U64);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, vtable, off));
        let pp = self.operand_place(p, Ty::Ptr);
        let entry = Place {
            local: pp.local,
            proj: [Proj::Deref(Ty::Ptr)].into(),
        };
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(entry)))
    }

    /// The integer in slot `slot` of `vtable`.
    pub(in crate::lower) fn dispatch_word(&mut self, vtable: Operand, slot: i128) -> Operand {
        let off = cint(8 * (slot + HIDDEN), Ty::U64);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, vtable, off));
        let pp = self.operand_place(p, Ty::Ptr);
        let entry = Place {
            local: pp.local,
            proj: [Proj::Deref(Ty::U64)].into(),
        };
        self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(entry)))
    }
}
