//! What the cycle collector (#3119; docs/internals/design/cycles.md "The collector", rt_abi.md
//! "Cycle collector") needs of a cycle-capable class: its descriptor, four words of static data
//! (its trace glue, dispose glue, field drop glue and free glue, each taking the object as one
//! word), the glue behind the last three, and the program's table of `(trace glue, descriptor)`
//! pairs that std's `cycleTableSet` copies and sorts at the start (`entry.rs`).
//! The collector finds a type by its trace glue's address, so no link may fold identical functions
//! into one (velt_codegen_llvm `Target::function_sections`).
//!
//! A collection frees its garbage in passes (std's cycles_collect.velt): every object's dispose
//! first, then every object's fields, then every block, so no dispose sees a field another
//! object's drop released. `ObjDrop` does the three for one object; these are its parts.

use super::super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::super::operand::proj;
use super::super::{cint, unit, FnLower, Glue, Work};
use crate::vir::{
    self, BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator,
};
use rustc_hash::FxHashSet;
use velt_sema::hir::{DefId, TyId, TyKind};

impl FnLower<'_, '_> {
    /// `Glue::CycleDispose`: the user's `[Symbol.dispose]()`, for a class that has one.
    pub(super) fn cycle_dispose_body(&mut self, obj: vir::Local, ty: TyId) {
        self.call_dispose_hook(Operand::Copy(Place::local(obj)), ty);
        self.terminate(Terminator::Return(unit()));
    }

    /// `Glue::CycleFields`: what a view gives up (`leave_views`), then the fields of `ObjDrop`, one
    /// after the other, the block kept. A panic
    /// out of a field's drop during a collection is step E's (cycles.md).
    pub(super) fn cycle_fields_body(&mut self, obj: vir::Local, ty: TyId) {
        let p = Place::local(obj);
        self.leave_views(Operand::Copy(p.clone()), ty);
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

    /// Before the allocation of a `new` of class `ty`: std's `cycleSafepoint`, where a collection
    /// that is due runs. Only a `new` in the program's own code: std's hooks allocate too, in
    /// places sema takes as running no code of the program (`intrinsic_code.rs`).
    pub(in crate::lower) fn cycle_safepoint(&mut self, ty: TyId) {
        if self.dead() || !self.cx.tracked_class(ty) || self.in_std() {
            return;
        }
        hooks::cycle_safepoint(self, Construct::Cycles).emit(self);
    }

    /// Emits `run`, which calls code of the program from a drop, between std's `cycleHold` and
    /// `cycleUnhold`: a collection it started would trace the object being dropped. A panic out of
    /// it lets go too (an unwind pad). In a program without tracked classes, `run` alone.
    pub(in crate::lower) fn held_from_collecting(&mut self, run: impl FnOnce(&mut Self)) {
        if self.dead() || !self.cx.collects_cycles() || self.cycle_roots().is_empty() {
            return run(self);
        }
        hooks::cycle_hold(self, Construct::Cycles).emit(self);
        let key = self.temp(vir::Ty::U8);
        let let_go: crate::lower::cleanup::Awaited = std::rc::Rc::new(|lw| {
            hooks::cycle_unhold(lw, Construct::Cycles).emit(lw);
        });
        let held = self.pads.popped.len();
        let entry = super::super::DropEntry::Run(key, let_go.clone(), let_go);
        self.pads.popped.push(entry);
        run(self);
        self.pads.popped.truncate(held);
        if !self.dead() {
            hooks::cycle_unhold(self, Construct::Cycles).emit(self);
        }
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

    /// The class hierarchies the last pass closed as on a cycle the collector can walk (none where
    /// the set was not computed).
    fn cycle_roots(&self) -> Vec<DefId> {
        (self.cx.boxing.cycles.0.as_ref())
            .map_or_else(Vec::new, |c| c.walked.iter().copied().collect())
    }

    /// `Glue::CycleFree`: the block of `ObjDrop`, its fields gone.
    pub(super) fn cycle_free_body(&mut self, obj: vir::Local, ty: TyId) {
        self.object_free(Operand::Copy(Place::local(obj)), ty);
        self.terminate(Terminator::Return(unit()));
    }
}

impl super::super::Cx<'_> {
    /// The descriptor of cycle-capable class `ty` (made once): `{ trace, dispose, fields, free }`,
    /// `dispose` 0 for a class without a `[Symbol.dispose]()`.
    pub(in crate::lower) fn cycle_desc(&mut self, ty: TyId) -> StaticId {
        if let Some(&id) = self.cycle_descs.get(&ty) {
            return id;
        }
        let disposes = match self.kind(ty) {
            TyKind::Adt(d, _) => self.dispose_of(d).is_some(),
            _ => false,
        };
        let words = [
            Some(Glue::Trace),
            disposes.then_some(Glue::CycleDispose),
            Some(Glue::CycleFields),
            Some(Glue::CycleFree),
        ];
        let relocs = words
            .into_iter()
            .enumerate()
            .filter_map(|(i, g)| Some(((i * 8) as u32, g?)))
            .map(|(at, g)| (at, Const::Func(self.func(Work::Glue(g, ty)))))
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

    /// Notes that trace glue reports a counted block with the trace glue `work`: in a program with
    /// the collector, one it looks through (`cycle_table_fill`). Not a class, whose objects have
    /// descriptors, nor lock-set, whose objects another task may reach.
    pub(in crate::lower) fn note_cycle_block(&mut self, work: Work) {
        if self.collects_cycles() {
            self.cycle_blocks.insert(work);
        }
    }

    /// Does a block with the trace glue `work` lead to an object of a tracked class through what
    /// trace glue reports?
    fn leads_to_tracked(&mut self, work: &Work) -> bool {
        let mut stack = match work {
            Work::Glue(Glue::Trace, t) => vec![*t],
            Work::Glue(Glue::WeakBoxTrace, t) => self.weak_refs_inline(None, *t),
            Work::EnvTrace(def, targs) => (self.env_owned(*def, targs).into_iter())
                .flat_map(|(t, _)| self.weak_refs_inline(None, t))
                .collect(),
            _ => vec![],
        };
        let mut seen = FxHashSet::default();
        while let Some(t) = stack.pop() {
            if self.tracked_class(t) {
                return true;
            }
            if seen.insert(t) {
                stack.extend(self.weak_refs_of(None, t));
            }
        }
        false
    }

    /// Fills the table `main` registers (`cycle_table`), if it made one, with every descriptor
    /// made: in the order they were made, which std's `cycleTableSet` sorts by address. Then the
    /// blocks to look through, each with the word 1 (std's `BLOCK`) for a descriptor.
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
        let noted: Vec<Work> = self.cycle_blocks.iter().cloned().collect();
        let mut blocks: Vec<_> = (noted.into_iter())
            .filter(|w| self.leads_to_tracked(w))
            .map(|w| self.func(w))
            .collect();
        blocks.sort_by_key(|f| f.0);
        let n = descs.len() + blocks.len();
        let mut bytes = vec![0u8; 8 + n * 16];
        bytes[..8].copy_from_slice(&(n as u64).to_le_bytes());
        for (i, trace) in blocks.into_iter().enumerate() {
            let at = 8 + (descs.len() + i) * 16;
            relocs.push((at as u32, Const::Func(trace)));
            bytes[at + 8] = 1;
        }
        let data = &mut self.statics[table.0 as usize];
        data.bytes = bytes;
        data.relocs = relocs;
    }
}

/// The address of static `id` as an operand (a descriptor for `release_cycle`, the table).
pub(in crate::lower) fn static_addr(id: StaticId) -> Operand {
    Operand::Const(Const::Static(id), vir::Ty::Ptr)
}
