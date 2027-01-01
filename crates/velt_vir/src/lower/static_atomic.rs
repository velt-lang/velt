//! Static atomics (docs/internals/design/atomics.md): a module `const` made by
//! `new Atomic<T>(literal)` (sema `static_atomic_init`) has no module state slot. Its word is
//! writable data (`StaticData::mutable`) that starts as the literal, one per program, and the
//! `velt_atomic_*` externs change it in place: no module block, so no module lock.
//!
//! An `Atomic<shared<T> | null>` made with `null` is one too, and its word owns the reference it
//! holds. Module state is dropped at exit for the leak counters, and so are these references: a
//! function releases them (`Work::StaticsDrop`), in a table that the program's end hands std's
//! checking allocator (`heapEnd`), which calls it then, under the JIT as in a linked program.
//! `velt/sync/epoch`'s registry is one of them.

use velt_common::std_hooks::prebuilt;
use velt_sema::hir::{self, ExprKind as K, TyKind};

use super::atomic::is_atomic;
use super::operand::proj;
use super::record::{self, stored_def};
use super::thread_local::literal_word;
use super::{FnLower, ScopeKind, Work};
use crate::lower::record::Overview;
use crate::vir::{
    Const, Function, Linkage, Operand, Place, Proj, Rvalue, StaticData, StaticId, Ty,
};

impl FnLower<'_, '_> {
    /// The place of global `d`'s `Atomic` when `d` is a static atomic.
    pub(super) fn static_atomic(&mut self, d: hir::DefId) -> Option<Place> {
        let id = self.static_atomic_data(d)?;
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            return None;
        };
        let vt = self.cx.ty(g.ty);
        let addr = Operand::Const(Const::Static(id), Ty::Ptr);
        Some(proj(&self.operand_place(addr, Ty::Ptr), Proj::Deref(vt)))
    }

    /// Is global `d` a static atomic?
    pub(super) fn is_static_atomic(&mut self, d: hir::DefId) -> bool {
        self.static_atomic_data(d).is_some()
    }

    /// The data holding static atomic `d`'s word, made on first use; `None` for any other
    /// global.
    fn static_atomic_data(&mut self, d: hir::DefId) -> Option<StaticId> {
        // What the definition alone rules out is no question of its own.
        if !matches!(self.cx.hir.def(d), hir::Def::Global(g)
            if !g.is_slot && matches!(g.init.kind, K::AdtLit { .. }))
        {
            return None;
        }
        let say = |s: &Option<StaticId>| stored_def(d, s.is_some());
        record::answer_as("static_atomic", d, |_| self.find_static_atomic(d), say)
    }

    fn find_static_atomic(&mut self, d: hir::DefId) -> Option<StaticId> {
        if let Some(known) = self.cx.static_atomics.get(&d) {
            super::module_state::waves::wave_asked("static atomic", &d);
            return *known;
        }
        let found = match self.cx.hir.def(d) {
            hir::Def::Global(g) if !g.is_slot => match &g.init.kind {
                // A computed starting value in std, whose constants are not kept in the module
                // state, stays evaluated at each use (sema `static_atomic_init`).
                K::AdtLit { def, fields, .. }
                    if is_atomic(self.cx, *def) && fields.len() == 1 && literal(&fields[0]) =>
                {
                    Some((g.name.clone(), g.ty, fields[0].clone()))
                }
                _ => None,
            },
            _ => None,
        };
        let id = found.map(|(name, ty, init)| {
            let (vt, half) = match self.cx.kind(ty) {
                TyKind::Adt(_, targs) if targs.len() == 1 => {
                    (self.cx.ty(targs[0]), self.cx.half(targs[0]))
                }
                k => super::ice(format_args!("static atomic of type {k:?}")),
            };
            let bits = match vt {
                Ty::Bool => 8,
                t => t.scalar_size().unwrap_or(8) * 8,
            };
            let w = literal_word(&init, vt, half, bits);
            let bytes = w.to_le_bytes()[..(bits / 8) as usize].to_vec();
            // A process static's word is the program's under its symbol, which the objects of
            // prebuilt hook modules import (velt_common `std_hooks/prebuilt.rs`, "State"); the ones
            // only the executor's object reads, where the build may link it (`shares_static`).
            let symbol = (prebuilt::process_static(&name))
                .filter(|h| prebuilt::shares_static(h, self.cx.executor_object))
                .map(prebuilt::static_symbol);
            let linkage = match symbol {
                Some(_) => Linkage::Export,
                None => Linkage::Internal,
            };
            let id = StaticId(self.cx.statics.len() as u32);
            self.cx.statics.push(StaticData {
                align: bits / 8,
                bytes,
                relocs: vec![],
                // The type is part of it: an edit changing it gets a new word (`velt dev`).
                mutable: Some(crate::tls::stable_id(&format!("{name}:{vt:?}"))),
                symbol,
                linkage,
                ..Default::default()
            });
            id
        });
        super::module_state::waves::wave_told("static atomic", &d);
        self.cx.static_atomics.insert(d, id);
        id
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// The table of the process statics (rt_abi.md "Process statics", #2779), with std's checking
    /// allocator: read-only data, its size and the function releasing the references static
    /// atomics hold, which `heapEnd` calls at exit before it counts leaks (`entry.rs`
    /// `heap_end`), under the JIT as in a linked program. None when the program has no such
    /// static atomic, or runs without the checks. The release is filled in once the program is
    /// built (`Cx::statics_drop`): only a static atomic the code uses needs it, whatever else std
    /// defines. std's process statics
    /// (velt_common `std_hooks.rs`, `process_static`) are std's own words: natively the link
    /// defines those a linked object imports and the program's code doesn't reach (veltc
    /// `std_cache/prebuilt.rs`).
    pub(super) fn register_statics(&mut self) {
        if super::c_call::wasm32(&self.cx.target) {
            // On WebAssembly each process static the program has (its global checked) is defined
            // and exported, whether or not the program's own code reads it, for the executor's
            // object. No table: the WebAssembly runtime has no leak counters.
            for h in velt_common::std_hooks::HOOKS.iter() {
                if matches!(h.sig, velt_common::hook_sig::Sig::ProcessStatic) {
                    if let Some(d) = self.cx.global_def(h.qualified()) {
                        self.static_atomic_data(d);
                    }
                }
            }
            return;
        }
        // The `undefined` box of an unset array field is freed there too (#4320).
        if self
            .cx
            .reference_statics(super::record::never_kept("the static atomics"))
            .is_empty()
            && !self.cx.undefined_arrays()
        {
            return;
        }
        // The runtime reads nothing of the table: `heapEnd` with std's checking allocator
        // (`entry.rs` `heap_end`) calls the release from it, the one reader: a table only then.
        if self.cx.heap_checks {
            self.cx.statics_table = Some(self.statics_table_data());
        }
    }

    /// The table's read-only data (rt_abi.md "Process statics"): its size, then the release
    /// (filled in by `Cx::statics_drop`), 0 until filled.
    fn statics_table_data(&mut self) -> StaticId {
        const SIZE: u64 = 16;
        let mut bytes = vec![0u8; SIZE as usize];
        bytes[..8].copy_from_slice(&SIZE.to_le_bytes());
        let id = StaticId(self.cx.statics.len() as u32);
        self.cx.statics.push(StaticData {
            bytes,
            align: 8,
            relocs: vec![],
            mutable: None,
            ..Default::default()
        });
        id
    }

    /// `()`: releases the reference each static atomic the program uses holds, and empties its
    /// word. Built after every other function (`lower_program`), so the uses are known.
    pub(super) fn build_statics_drop(cx: &'c mut super::Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        lw.push_scope(ScopeKind::Block);
        for (d, t) in lw
            .cx
            .reference_statics(super::record::never_kept("the static atomics"))
        {
            // One no code uses has no word to release (and gets none here): a program that
            // never holds a `shared` value in an `Atomic` keeps no static for epoch's registry.
            if !matches!(lw.cx.static_atomics.get(&d), Some(Some(_))) {
                continue;
            }
            let Some(atomic) = lw.static_atomic(d) else {
                continue;
            };
            // The word is the `Atomic`'s one field.
            let addr = lw.addr(atomic);
            let word = proj(&lw.operand_place(addr, Ty::Ptr), Proj::Deref(Ty::Ptr));
            let old = lw.copy_to_temp(Operand::Copy(word.clone()), Ty::Ptr);
            let null = Operand::Const(Const::int(0), Ty::Ptr);
            lw.assign(word, Rvalue::Use(null));
            lw.drop_glue(Place::local(old), t);
        }
        lw.free_undefined_array();
        lw.terminate(crate::vir::Terminator::Return(super::unit()));
        lw.scopes.clear();
        lw.finish("_Gstatics_drop".into(), vec![], Ty::Unit)
    }
}

impl super::Cx<'_> {
    /// Once every other function is built: when the code uses a static atomic holding a
    /// reference, the function releasing them, in the statics table (`register_statics`).
    /// Whether it queued it.
    pub(super) fn statics_drop(&mut self) -> bool {
        let Some(table) = self.statics_table.take() else {
            return false;
        };
        if !self.statics_used() {
            return false;
        }
        let f = self.func(Work::StaticsDrop);
        self.statics[table.0 as usize]
            .relocs
            .insert(0, (8, Const::Func(f)));
        true
    }

    /// Does the code use a static atomic holding a reference (`statics_drop`)?
    pub(super) fn statics_used(&mut self) -> bool {
        self.undefined_arrays()
            || (self
                .reference_statics(super::record::never_kept("the static atomics"))
                .into_iter())
            .any(|(d, _)| matches!(self.static_atomics.get(&d), Some(Some(_))))
    }

    /// The module constant whose qualified name is `name` (a process static, `std_hooks.rs`).
    pub(in crate::lower) fn global_def(&self, name: &str) -> Option<hir::DefId> {
        crate::lower::record::answer("global", name, |o| self.find_global_def(name, o))
    }

    fn find_global_def(&self, name: &str, o: Overview<'_>) -> Option<hir::DefId> {
        let found = (self.hir.all_defs(o).iter())
            .position(|d| matches!(d, hir::Def::Global(g) if g.name == name));
        found.map(|i| hir::DefId(i as u32))
    }

    /// The static atomics of the checked program that hold a reference (an
    /// `Atomic<shared<T> | null>` made with `null`), in definition order, with their value type.
    /// Read from the program, not from the static data made so far: a function lowered after
    /// `velt_main` may be the first to use one.
    fn reference_statics(&mut self, o: Overview<'_>) -> Vec<(hir::DefId, hir::TyId)> {
        let mut out = vec![];
        let hir = self.hir;
        for (i, def) in hir.all_defs(o).iter().enumerate() {
            let hir::Def::Global(g) = def else {
                continue;
            };
            let static_atomic = !g.is_slot
                && matches!(&g.init.kind, K::AdtLit { def, fields, .. }
                    if is_atomic(self, *def) && fields.len() == 1 && literal(&fields[0]));
            if !static_atomic {
                continue;
            }
            let TyKind::Adt(_, targs) = self.kind(g.ty) else {
                continue;
            };
            let Some(&t) = targs.first() else {
                continue;
            };
            let reference = match self.kind(t) {
                TyKind::Shared(_) => true,
                TyKind::Option(inner, _) => matches!(self.kind(inner), TyKind::Shared(_)),
                _ => false,
            };
            if reference {
                out.push((hir::DefId(i as u32), t));
            }
        }
        out
    }
}

/// A literal, or a negated number literal (sema's `is_literal`).
fn literal(e: &hir::Expr) -> bool {
    match &e.kind {
        K::Lit(_) => true,
        K::Unary {
            op: hir::UnOp::Neg,
            expr,
        } => matches!(expr.kind, K::Lit(_)),
        _ => false,
    }
}
