//! What the cycle collector (#3119; docs/internals/design/cycles.md "The collector", rt_abi.md
//! "Cycle collector") needs of a cycle-capable class: its descriptor, four words of static data
//! (its trace glue, dispose glue, field drop glue and free glue, each taking the object as one
//! word), the glue behind the last three, and the program's table of `(trace glue, descriptor)`
//! pairs that std's `cycleTableSet` copies and sorts at the start (`entry.rs`).
//!
//! A collection frees its garbage in passes (std's cycles.velt `freeAll`): every object's dispose
//! first, then every object's fields, then every block, so no dispose sees a field another
//! object's drop released. `ObjDrop` does the three for one object; these are its parts.

use super::super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::super::operand::proj;
use super::super::{cint, unit, FnLower, Glue, Work};
use crate::vir::{
    self, BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator,
};
use velt_sema::hir::{DefId, TyId};

impl FnLower<'_, '_> {
    /// `Glue::CycleDispose`: the dispose step of `ObjDrop` (`call_dispose`): the user's
    /// `[Symbol.dispose]()` and a view's or record view's own release.
    pub(super) fn cycle_dispose_body(&mut self, obj: vir::Local, ty: TyId) {
        self.call_dispose(Operand::Copy(Place::local(obj)), ty);
        self.terminate(Terminator::Return(unit()));
    }

    /// `Glue::CycleFields`: the fields of `ObjDrop`, one after the other, the block kept. A panic
    /// out of a field's drop during a collection is step E's (cycles.md).
    pub(super) fn cycle_fields_body(&mut self, obj: vir::Local, ty: TyId) {
        let p = Place::local(obj);
        let tys = self.cx.adt_field_tys(ty);
        for (i, t) in tys.into_iter().enumerate() {
            self.drop_field(&p, ty, i as u32, t, None);
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// In `main`, before any object is released: the program's descriptor table given to std
    /// (`cycleTableSet(at, n)`), its count read from the table's first word, which is filled in
    /// once every function is built (`Cx::cycle_table_fill`). Only in a program with a
    /// cycle-capable class.
    pub(in crate::lower) fn register_cycle_table(&mut self) {
        if !self.cx.collects_cycles() || self.cycle_roots().is_empty() {
            return;
        }
        let table = self.cx.cycle_table();
        let t = self.as_usize(static_addr(table));
        let n = proj(
            &self.operand_place(static_addr(table), vir::Ty::Ptr),
            Proj::Deref(vir::Ty::U64),
        );
        let n = self.rvalue_temp(vir::Ty::U64, Rvalue::Use(Operand::Copy(n)));
        let at = self.rvalue_temp(
            vir::Ty::U64,
            Rvalue::Binary(BinOp::Add, t, cint(8, vir::Ty::U64)),
        );
        hooks::cycle_table_set(
            self,
            Construct::Cycles,
            ty::USize::arg(at),
            ty::USize::arg(n),
        )
        .emit(self);
    }

    /// At the program's normal end: std's `cyclesExit`, where the end can tell that cyclic
    /// garbage is still allocated: a leak-checked build (`LowerOptions::heap_checks`), or a
    /// cycle-capable class with a dispose. Otherwise the process exits with it, as Node runs no
    /// finalizers at exit (cycles.md "The collector").
    pub(in crate::lower) fn cycles_exit(&mut self) {
        if self.dead() {
            return;
        }
        if !self.cx.collects_cycles() || self.cycle_roots().is_empty() {
            return;
        }
        let roots = self.cycle_roots();
        let disposes = roots.iter().any(|&d| self.cx.dispose_of(d).is_some());
        if self.cx.heap_checks || disposes {
            hooks::cycles_exit(self, Construct::Cycles).emit(self);
        }
    }

    /// The class hierarchies the last pass closed as cycle-capable (none where the set was not
    /// computed).
    fn cycle_roots(&self) -> Vec<DefId> {
        (self.cx.boxing.cycles.0.as_ref())
            .map_or_else(Vec::new, |c| c.roots.iter().copied().collect())
    }

    /// `Glue::CycleFree`: the block of `ObjDrop`, its fields gone.
    pub(super) fn cycle_free_body(&mut self, obj: vir::Local, ty: TyId) {
        self.object_free(Operand::Copy(Place::local(obj)), ty);
        self.terminate(Terminator::Return(unit()));
    }
}

impl super::super::Cx<'_> {
    /// The descriptor of cycle-capable class `ty` (made once): `{ trace, dispose, fields, free }`.
    pub(in crate::lower) fn cycle_desc(&mut self, ty: TyId) -> StaticId {
        if let Some(&id) = self.cycle_descs.get(&ty) {
            return id;
        }
        let words = [
            Work::Glue(Glue::Trace, ty),
            Work::Glue(Glue::CycleDispose, ty),
            Work::Glue(Glue::CycleFields, ty),
            Work::Glue(Glue::CycleFree, ty),
        ];
        let relocs = words
            .into_iter()
            .enumerate()
            .map(|(i, w)| ((i * 8) as u32, Const::Func(self.func(w))))
            .collect();
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 32],
            align: 8,
            relocs,
            ..Default::default()
        });
        self.cycle_descs.insert(ty, id);
        id
    }

    /// The program's table for `cycleTableSet` (made once, by `main`, `entry.rs`): a count word,
    /// then a `(trace glue, descriptor)` pair per descriptor, filled in by [`Self::cycle_table_fill`]
    /// once every function is built, so every release site has made its type's descriptor.
    pub(in crate::lower) fn cycle_table(&mut self) -> StaticId {
        if let Some(id) = self.cycle_table {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            ..Default::default()
        });
        self.cycle_table = Some(id);
        id
    }

    /// Fills the table `main` registers (`cycle_table`), if it made one, with every descriptor
    /// made: in the order they were made, which std's `cycleTableSet` sorts by address.
    pub(in crate::lower) fn cycle_table_fill(&mut self) {
        let Some(table) = self.cycle_table else {
            return;
        };
        let mut descs: Vec<(TyId, StaticId)> =
            self.cycle_descs.iter().map(|(&t, &d)| (t, d)).collect();
        descs.sort_by_key(|&(_, d)| d.0);
        let mut relocs = vec![];
        for (i, (t, d)) in descs.iter().enumerate() {
            let trace = self.func(Work::Glue(Glue::Trace, *t));
            relocs.push(((8 + i * 16) as u32, Const::Func(trace)));
            relocs.push(((8 + i * 16 + 8) as u32, Const::Static(*d)));
        }
        let mut bytes = vec![0u8; 8 + descs.len() * 16];
        bytes[..8].copy_from_slice(&(descs.len() as u64).to_le_bytes());
        let data = &mut self.statics[table.0 as usize];
        data.bytes = bytes;
        data.relocs = relocs;
    }
}

/// The address of static `id` as an operand (a descriptor for `release_cycle`, the table).
pub(in crate::lower) fn static_addr(id: StaticId) -> Operand {
    Operand::Const(Const::Static(id), vir::Ty::Ptr)
}
