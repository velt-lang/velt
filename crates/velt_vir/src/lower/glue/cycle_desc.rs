//! What the cycle collector (#3119; docs/internals/design/cycles.md "The collector", rt_abi.md
//! "Cycle collector") needs of a cycle-capable class: its descriptor, six words of static data
//! (its trace glue, dispose glue and field drop glue, each taking the object as one word, the size
//! of its block, whether it may hold what trace glue does not report, and the glue that clears the weak
//! references to the object), the glue behind them, and the program's table of `(trace glue,
//! descriptor)` pairs that std's first collection copies and sorts (`entry.rs`).
//! The collector finds a type by its trace glue's address, so no link may fold identical functions
//! into one (velt_codegen_llvm `Target::function_sections`).
//!
//! A collection frees its garbage in passes (std's cycles_collect.velt): every object's dispose
//! first, then every object's fields, then every block, so no dispose sees a field another
//! object's drop released. `ObjDrop` does the three for one object; these are its parts.

use super::super::boxing::refs::Node;
use super::super::closure::closure_name;
use super::super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::super::operand::proj;
use super::super::record::{self, Say};
use super::super::{cint, unit, FnLower, Glue, Work};
use crate::vir::{
    self, BinOp, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator,
};
use rustc_hash::FxHashSet;
use velt_sema::hir::{DefId, TyId, TyKind};

impl FnLower<'_, '_> {
    /// The glue `g` of a descriptor for the object whose address is the word `w`.
    pub(super) fn cycle_part_body(&mut self, g: Glue, w: vir::Local, ty: TyId) {
        let obj = self.temp(vir::Ty::Ptr);
        let at = self.cast_to(Operand::Copy(Place::local(w)), vir::Ty::U64, vir::Ty::Ptr);
        self.assign(Place::local(obj), Rvalue::Use(at));
        match g {
            Glue::CycleDispose => self.cycle_dispose_body(obj, ty),
            Glue::CycleGone => {
                self.weak_gone(Operand::Copy(Place::local(obj)));
                self.terminate(Terminator::Return(unit()));
            }
            Glue::CycleCell => {
                let vt = self.cx.ty(ty);
                self.drop_glue(proj(&Place::local(obj), Proj::Deref(vt)), ty);
                self.terminate(Terminator::Return(unit()));
            }
            _ => self.cycle_fields_body(obj, ty),
        }
    }

    /// `Glue::CycleDispose`: the user's `[Symbol.dispose]()`, for a class that has one.
    fn cycle_dispose_body(&mut self, obj: vir::Local, ty: TyId) {
        self.call_dispose_hook(Operand::Copy(Place::local(obj)), ty);
        self.terminate(Terminator::Return(unit()));
    }

    /// `Glue::CycleFields`: what a view gives up (`leave_views`), then the fields of `ObjDrop`, one
    /// after the other, the block kept. A panic
    /// out of a field's drop during a collection is step E's (cycles.md).
    fn cycle_fields_body(&mut self, obj: vir::Local, ty: TyId) {
        let p = Place::local(obj);
        if self.cx.boxed(ty) {
            let payload = self.cx.payload_ty(ty);
            self.drop_inline(&proj(&p, Proj::Deref(payload)), ty);
            return self.terminate(Terminator::Return(unit()));
        }
        self.leave_views(Operand::Copy(p.clone()), ty);
        let tys = self.cx.part_types(ty);
        for (i, t) in tys.into_iter().enumerate() {
            self.drop_field(&p, ty, i as u32, t, None);
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// In `main`, before any object is released: the program's descriptor table given to std
    /// (`cycleTableSet(at, n, slots)`), its count read from the table's first word, which is filled in
    /// once every function is built (`Cx::cycle_table_fill`). Only in a program with a
    /// cycle-capable class.
    pub(in crate::lower) fn register_cycle_table(&mut self) {
        if !self.cx.collects_cycles() || !self.has_cycle_roots() {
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
        let slots = static_addr(self.cx.cycle_slots_word());
        let slots = self.as_usize(slots);
        hooks::cycle_table_set(
            self,
            Construct::Cycles,
            ty::USize::arg(at),
            ty::USize::arg(n),
            ty::USize::arg(slots),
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

    /// Before an object literal of type `ty` is made, as before a `new`. Sema doesn't take a literal for a
    /// place that runs code of the program: std's `cycleSafepointKeeping`, where a collection may.
    pub(in crate::lower) fn cycle_safepoint_literal(&mut self, ty: TyId) {
        if !self.cx.collections_run_code() {
            return self.cycle_safepoint(ty);
        }
        if self.dead() || !self.cx.tracked_class(ty) || self.in_std() {
            return;
        }
        hooks::cycle_safepoint_keeping(self, Construct::Cycles).emit(self);
    }

    /// Before a captured variable of type `ty` gets its cell, as before an object literal: a program may make
    /// cycles of closures and such cells alone.
    pub(in crate::lower) fn cycle_safepoint_cell(&mut self, ty: TyId) {
        if self.dead() || !self.cx.cycle_cell(ty) || self.in_std() {
            return;
        }
        match self.cx.collections_run_code() {
            true => hooks::cycle_safepoint_keeping(self, Construct::Cycles).emit(self),
            false => hooks::cycle_safepoint(self, Construct::Cycles).emit(self),
        };
    }

    /// Before a call copies what its closure captured, for itself (an async closure's state) or for
    /// a function in `shared(...)`: such a copy of a cycle is garbage when the call is over, and a
    /// program that only calls the function makes no `new` a collection could run at. The callee's
    /// own first statement might be one, so the same holds here as there.
    pub(in crate::lower) fn cycle_safepoint_copying(&mut self) {
        // (Std's own code first: it is the same in a program that collects.)
        if self.dead() || self.in_std() || !self.cx.collects_cycles() || !self.has_cycle_roots() {
            return;
        }
        hooks::cycle_safepoint(self, Construct::Cycles).emit(self);
    }

    /// Emits `run`, which calls code of the program from a drop, between std's `cycleHold` and
    /// `cycleUnhold`: a collection it started would trace the object being dropped. A panic out of
    /// it lets go too (an unwind pad). In a program without tracked classes, `run` alone.
    pub(in crate::lower) fn held_from_collecting(&mut self, run: impl FnOnce(&mut Self)) {
        if self.dead() || !self.cx.collects_cycles() || !self.has_cycle_roots() {
            return run(self);
        }
        let before = self.temp(vir::Ty::U64);
        hooks::cycle_hold(self, Construct::Cycles).emit_to(self, Place::local(before));
        let key = self.temp(vir::Ty::U8);
        let let_go: crate::lower::cleanup::Awaited =
            std::rc::Rc::new(move |lw| lw.cycle_unhold(before));
        let held = self.pads.popped.len();
        let entry = super::super::DropEntry::Run(key, let_go.clone(), let_go);
        self.pads.popped.push(entry);
        run(self);
        self.pads.popped.truncate(held);
        if !self.dead() {
            self.cycle_unhold(before);
        }
    }

    /// Std's `cycleUnhold`, given what `cycleHold` gave.
    fn cycle_unhold(&mut self, before: vir::Local) {
        let before = ty::U64::arg(Operand::Copy(Place::local(before)));
        hooks::cycle_unhold(self, Construct::Cycles, before).emit(self);
    }

    /// At the program's normal end: std's `cyclesExit`, where the end can tell that cyclic
    /// garbage is still allocated: a leak-checked build (`LowerOptions::heap_checks`), or a
    /// tracked object whose end, or that of one it holds, the program sees. Otherwise the process exits
    /// with it, as Node runs no finalizers at exit (cycles.md "The collector").
    pub(in crate::lower) fn cycles_exit(&mut self) {
        if self.dead() {
            return;
        }
        if !self.cx.collects_cycles() || !self.has_cycle_roots() {
            return;
        }
        let (roots, mut objects) = (self.cycle_roots(), vec![]);
        if let Some(c) = &self.cx.boxing.cycles.0 {
            objects.extend(c.objects.iter().copied());
        }
        objects.sort_unstable();
        if self.cx.heap_checks || self.cx.end_of_any_is_seen(&roots, &objects) {
            hooks::cycles_exit(self, Construct::Cycles).emit(self);
        }
    }

    /// The class hierarchies the last pass closed as on a cycle the collector can walk (none where
    /// the set was not computed).
    pub(in crate::lower) fn cycle_roots(&self) -> Vec<DefId> {
        record::answer("cycle_roots", (), |_| {
            let mut all = (self.cx.boxing.cycles.0.as_ref())
                .map_or_else(Vec::new, |c| c.walked.iter().copied().collect());
            all.sort_unstable();
            all
        })
    }

    pub(in crate::lower) fn has_cycle_roots(&self) -> bool {
        record::answer("has_cycle_roots", (), |_| {
            (self.cx.boxing.cycles.0.as_ref()).is_some_and(|c| {
                !c.walked.is_empty() || !c.objects.is_empty() || !c.cells.is_empty()
            })
        })
    }
}

impl super::super::Cx<'_> {
    /// The descriptor of cycle-capable class `ty` (made once): `{ trace, dispose, fields, block,
    /// hides, gone }`, `dispose` 0 for a class without a `[Symbol.dispose]()`, `block` the bytes and
    /// the header of its counted block (`counted_block`; a number, where a function to free it would be
    /// one more per class), `hides` 1 for one
    /// whose objects may hold references its trace glue does not report ([`Self::hides`]), and 2 (a
    /// bit of its own, filled in with the table: drop_code.rs) for one whose drop may run code of the program, `gone` 0 for one no weak reference
    /// refers to.
    pub(in crate::lower) fn cycle_desc(&mut self, ty: TyId) -> StaticId {
        record::named("cycle_desc", || ty.say());
        let _apart = record::apart();
        if let Some(&id) = self.cycle_descs.get(&ty) {
            return id;
        }
        let disposes = match self.kind(ty) {
            TyKind::Adt(d, _) => self.dispose_of(d).is_some(),
            _ => false,
        };
        let words = [
            Some(self.own_trace(ty)),
            disposes.then_some(Glue::CycleDispose),
            Some(Glue::CycleFields),
            None,
            None,
            self.weak_capable(ty).then_some(Glue::CycleGone),
        ];
        debug_assert!(
            !self.is_generator_obj(ty),
            "no collection frees a generator"
        );
        let layout = match self.boxed(ty) {
            true => self.payload_ty(ty),
            false => vir::Ty::Agg(self.obj_agg(ty)),
        };
        let edges = match self.is_class(ty) {
            true => self.adt_edge_tys(ty),
            false => self.part_types(ty),
        };
        let id = self.cycle_desc_with(ty, words, layout, edges);
        self.cycle_descs.insert(ty, id);
        id
    }

    /// The descriptor of the tracked cells of variables of type `ty` ([`Self::cycle_cell`]), made once.
    pub(in crate::lower) fn cycle_cell_desc(&mut self, ty: TyId) -> StaticId {
        record::named("cycle_cell_desc", || ty.say());
        let _apart = record::apart();
        if let Some(&id) = self.cycle_cell_descs.get(&ty) {
            return id;
        }
        let words = [
            Some(Glue::WeakBoxTrace),
            None,
            Some(Glue::CycleCell),
            None,
            None,
            None,
        ];
        let layout = self.ty(ty);
        let id = self.cycle_desc_with(ty, words, layout, vec![ty]);
        // std's `D_CELL`: released once, so a task's end keeps it (std/lang/hooks/cycles_kept.velt).
        self.statics[id.0 as usize].bytes[32] |= 4;
        self.cycle_cell_descs.insert(ty, id);
        id
    }

    /// A descriptor of the glue `words` for `ty`, for a counted block of a `layout` that holds values of the
    /// types `edges`.
    fn cycle_desc_with(
        &mut self,
        ty: TyId,
        words: [Option<Glue>; 6],
        layout: vir::Ty,
        edges: Vec<TyId>,
    ) -> StaticId {
        let relocs = words
            .into_iter()
            .enumerate()
            .filter_map(|(i, g)| Some(((i * 8) as u32, g?)))
            .map(|(at, g)| (at, Const::Func(self.func(Work::Glue(g, ty)))))
            .collect();
        let (size, header) = self.counted_block(layout);
        let mut bytes = vec![0; 48];
        bytes[24..28].copy_from_slice(&size.to_le_bytes());
        bytes[28..32].copy_from_slice(&header.to_le_bytes());
        bytes[32] = u8::from(self.hides(edges));
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes,
            align: 8,
            relocs,
            ..Default::default()
        });
        id
    }

    /// The trace glue of an object of exactly the class `ty`.
    fn own_trace(&mut self, ty: TyId) -> Glue {
        match self.traceable(ty) {
            true => Glue::Trace,
            false => Glue::ObjTrace,
        }
    }

    /// May an object that holds values of the types `work` hold a reference its trace glue does not report: a function's
    /// captures, what an `any`, an interface value or a promise holds, `shared` values and a record
    /// view's source? An object of another counted class is reported, and asked for itself.
    fn hides(&mut self, mut work: Vec<TyId>) -> bool {
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::FnPtr { .. }
                | TyKind::Closure(_)
                | TyKind::Dyn(..)
                | TyKind::Promise(..)
                | TyKind::Shared(_) => return true,
                TyKind::Array(e) | TyKind::Option(e, _) => work.push(e),
                TyKind::Adt(..) if self.is_class(t) => {
                    if self.record_view(t) || !self.traceable(t) && !self.tracked_class(t) {
                        return true;
                    }
                    if !self.counted(t) {
                        work.extend(self.adt_edge_tys(t));
                    }
                }
                TyKind::Adt(..) | TyKind::Tuple(_) | TyKind::Result(..) => {
                    work.extend(self.part_types(t));
                }
                _ => {}
            }
        }
        false
    }

    /// The writable word std keeps the address of the tracked objects' slots in (std's
    /// cycles_slots.velt), which `untrack` finds an object's slot by. Made on first use, memoized
    /// under a key no content has (alignment 0).
    pub(in crate::lower) fn cycle_slots_word(&mut self) -> StaticId {
        let key = (b"cycle slots".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            mutable: Some(crate::tls::stable_id("velt.lower.cycle_slots")),
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// In `velt dev`, the word its host counts the swaps of functions in (async_fn/suspend.rs
    /// `note_swaps`), memoized as [`Self::cycle_slots_word`].
    pub(in crate::lower) fn swaps_word(&mut self) -> StaticId {
        let key = (b"swaps".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            mutable: Some(crate::tls::stable_id(crate::tls::SWAPS_WORD)),
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// The program's table for `cycleTableSet` (made once, by `main`, `entry.rs`): a count word,
    /// then a `(trace glue, descriptor)` pair per descriptor, filled in by [`Self::cycle_table_fill`]
    /// once every function is built, so every release site has made its type's descriptor.
    /// (`StaticData::is_glue_list` knows it by that form.)
    pub(in crate::lower) fn cycle_table(&mut self) -> StaticId {
        if let Some(id) = self.cycle_table {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            // A list, and no type's table, though it names their glue.
            address_free: true,
            ..Default::default()
        });
        self.cycle_table = Some(id);
        id
    }

    /// The trace glue of the blocks a collection looks through from the tracked classes `of`: the
    /// types of [`Self::ways_to_tracked`], and the environments of the closures and the cells of the
    /// variables they capture that lead to a tracked class. Every function is built by now: a block
    /// whose trace glue none of them names is one no collection meets, and has no entry.
    fn cycle_blocks(&mut self, of: Vec<TyId>, tracked: &[TyId]) -> Vec<vir::FuncId> {
        let (mut blocks, leads) = self.ways_to_tracked(of, tracked);
        blocks.sort_by_cached_key(|&t| (self.type_key(t), t.0));
        let mut fns: Vec<TyId> = (leads.iter())
            .filter_map(|n| match *n {
                Node::Ty(t) if self.holds_env(t) => Some(t),
                _ => None,
            })
            .collect();
        fns.sort_by_cached_key(|&t| (self.type_key(t), t.0));
        // The boxes of those held as `any`, and of generic ones.
        let boxes = fns.clone();
        let (mut envs, mut cells) = (vec![], vec![]);
        let mut met = FxHashSet::default();
        for t in fns {
            for (def, targs) in self.referring_closures(t).iter() {
                if !met.insert((*def, targs.clone())) {
                    continue;
                }
                let mut owned = self.env_owned(*def, targs);
                owned.retain(|&(c, _)| leads.contains(&Node::Ty(c)));
                if !owned.is_empty() {
                    envs.push((*def, targs.clone()));
                }
                cells.extend(owned.iter().filter(|(_, cell)| *cell).map(|&(c, _)| c));
            }
        }
        // (A tracked one has a descriptor.)
        cells.retain(|c| !tracked.contains(c));
        cells.sort_by_cached_key(|&t| (self.type_key(t), t.0));
        cells.dedup();
        // By name too, not in the order they were met: a version made from the one before meets them in another
        // than one made anew, and the two are compared.
        envs.sort_by_cached_key(|(d, targs)| {
            let name = self.instance_symbol(&closure_name(self.hir, *d), targs);
            (name, d.0)
        });
        let envs = envs.into_iter().map(|(d, targs)| Work::EnvTrace(d, targs));
        // The boxes that interface values share (trace_dyn.rs), and dynamic values.
        let mut shared = self.iface_boxes();
        shared.retain(|&t| leads.contains(&Node::Ty(t)));
        let held = self.value_boxes();
        shared.extend((held.into_iter()).filter(|&t| leads.contains(&Node::Boxed(t))));
        shared.sort_by_cached_key(|&t| (self.type_key(t), t.0));
        shared.dedup();
        let glue = |g: Glue, tys: Vec<TyId>| tys.into_iter().map(move |t| Work::Glue(g, t));
        (glue(Glue::Trace, blocks).chain(glue(Glue::WeakBoxTrace, cells)))
            .chain(boxes.into_iter().map(|t| Work::Glue(Glue::FnBoxTrace, t)))
            .chain(glue(Glue::TraceIn, shared))
            .chain(envs)
            .filter_map(|w| self.func_made(w))
            .collect()
    }

    /// Fills the table `main` registers (`cycle_table`), if it made one, with every descriptor
    /// made: in the order of their types' names, which the first collection sorts by address. Then
    /// the blocks to look through in the same order, each with the word 1 (std's `BLOCK`) for a
    /// descriptor, and the closures told by their environments' drop entries (`table_envs`).
    pub(in crate::lower) fn cycle_table_fill(&mut self) {
        let Some(table) = self.cycle_table else {
            return;
        };
        let by_name = |cx: &Self, of: &rustc_hash::FxHashMap<TyId, StaticId>| {
            let mut descs: Vec<(TyId, StaticId)> = of.iter().map(|(&t, &d)| (t, d)).collect();
            descs.sort_by_cached_key(|&(t, d)| (cx.type_key(t), d.0));
            descs
        };
        let objects = by_name(self, &self.cycle_descs);
        let cells = by_name(self, &self.cycle_cell_descs);
        let types: Vec<TyId> = objects.iter().chain(&cells).map(|&(t, _)| t).collect();
        let runs = self.drops_run_code(&types);
        let mut descs: Vec<(TyId, Glue, StaticId)> = vec![];
        for (t, d) in objects {
            descs.push((t, self.own_trace(t), d));
        }
        descs.extend((cells.iter()).map(|&(t, d)| (t, Glue::WeakBoxTrace, d)));
        let mut relocs = vec![];
        for (i, (t, trace, d)) in descs.iter().enumerate() {
            self.statics[d.0 as usize].bytes[32] |= u8::from(runs.contains(t)) << 1;
            let trace = self.func(Work::Glue(*trace, *t));
            relocs.push(((8 + i * 16) as u32, Const::Func(trace)));
            relocs.push(((8 + i * 16 + 8) as u32, Const::Static(*d)));
        }
        let of = types[..types.len() - cells.len()].to_vec();
        let cells: Vec<TyId> = cells.into_iter().map(|(t, _)| t).collect();
        let blocks = self.cycle_blocks(of, &cells);
        let envs = self.table_envs();
        let n = descs.len() + blocks.len() + envs.len();
        let mut bytes = vec![0u8; 8 + n * 16];
        bytes[..8].copy_from_slice(&(n as u64).to_le_bytes());
        let mut blocks_end = 8 + descs.len() * 16;
        for (i, trace) in blocks.into_iter().enumerate() {
            let at = 8 + (descs.len() + i) * 16;
            relocs.push((at as u32, Const::Func(trace)));
            bytes[at + 8] = 1;
            blocks_end = at + 16;
        }
        for (i, (drop, trace)) in envs.into_iter().enumerate() {
            let at = blocks_end + i * 16;
            relocs.push((at as u32, Const::Func(drop)));
            relocs.push((at as u32 + 8, Const::Func(trace)));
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
