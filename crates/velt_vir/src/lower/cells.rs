//! Shared cells of captured variables (docs/internals/design/semantics.md "Closures and captured
//! variables", `LocalDef::boxed`): such a variable is a counted heap block holding its value.
//! Its VIR local holds the cell pointer and is *indirect*, so every read and write goes through
//! the cell; an escaping closure capturing it stores the cell pointer in its environment (one
//! more reference) and reads through it too. The function's own reference is released at scope
//! exit (the value is dropped with the last reference); reassigning the variable drops the old
//! value in place.
//!
//! With `LowerOptions::cell_checks` (debug builds by a debug compiler) every cell's creation,
//! count change, hand-over to another task and free, and every call of a closure assigning a
//! captured cell, is also reported to the executor in Velt's check (std/lang/hooks/
//! sched_cells.velt), which stops the program when two tasks use one cell (#916). A program that
//! runs nothing on the executor has no task to tell apart and reports nothing (`std_cells`,
//! sched.rs), nor does a WebAssembly one (one thread). Without `cell_checks` the generated code
//! is unchanged.

use velt_sema::hir::{self, FnDef, LocalId, PassMode};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::tls::TlsCall;
use crate::vir::{Operand, Place, Proj, Ty};

/// What a cell check reports of a cell ([`FnLower::cell_check`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CellCheck {
    /// The program uses the cell (changes its count, or calls a closure assigning it).
    Use,
    /// The only reference to the cell moves to another task (transfer glue).
    Give,
    /// The cell (first argument) is a fresh copy of the second, made for another task.
    Copy,
    /// The cell is about to be freed.
    Free,
}

/// What a body does to give its calls to other tasks (async_fn/spawn.rs).
#[derive(Default)]
pub(super) struct Spawning {
    /// The next call lowered is spawned through a function value, vtable or interface: its
    /// arguments are transferred (transfer.rs). Taken by that call before anything else.
    pub(super) transfer_call: bool,
    /// A call was made for another task since that was last said to be over (`call_handing`).
    handing: bool,
    /// What the body's `spawn`s let go of (`FnDef::let_go`), and what the one being lowered does
    /// (drops.rs `let_go_now`).
    pub(super) let_go: Vec<(velt_common::Span, LocalId)>,
    pub(super) going: Vec<LocalId>,
}

impl FnLower<'_, '_> {
    /// A new cell for the (declared, not yet initialized) cell local `id`, holding the
    /// all-zero value (which drops as nothing) until it is assigned.
    pub(super) fn new_cell(&mut self, id: hir::LocalId) {
        let info = &self.info[id.0 as usize];
        let (Some(l), ty) = (info.vir, info.ty) else {
            return;
        };
        let vt = self.cx.ty(ty);
        self.cycle_safepoint_cell(ty);
        self.note_made_in_read(ty);
        let c = self.counted_alloc(vt);
        let name = self.locals[l.0 as usize].name().map(str::to_string);
        self.cell_check_new(c.clone(), name.as_deref());
        self.assign(Place::local(l), crate::vir::Rvalue::Use(c));
        // Every byte a drop may read, which for a union is more than its tag (`stmt.rs` `let_cell`
        // drops one that got no value).
        let p = self.local_place(id);
        self.zero_slot(&p, vt);
    }

    /// A new cell for a closure's capture of local `id`, holding `v`: a variable that is a cell
    /// in the closure alone (sema `reentrant.rs`). The environment has the only reference.
    pub(super) fn capture_cell(&mut self, id: hir::LocalId, v: Operand) -> Operand {
        let info = &self.info[id.0 as usize];
        let (l, ty) = (info.vir, info.ty);
        let vt = self.cx.ty(ty);
        self.note_made_in_read(ty);
        let v = Operand::Copy(Place::local(self.copy_to_temp(v, vt)));
        let c = self.counted_alloc(vt);
        let name = l.and_then(|l| self.locals[l.0 as usize].name().map(str::to_string));
        self.cell_check_new(c.clone(), name.as_deref());
        let at = self.operand_place(c.clone(), Ty::Ptr);
        self.store(proj(&at, Proj::Deref(vt)), v);
        c
    }

    /// Release the function's reference to the cell of local `id`.
    pub(super) fn release_cell(&mut self, id: hir::LocalId) {
        let info = &self.info[id.0 as usize];
        let (Some(l), ty) = (info.vir, info.ty) else {
            return;
        };
        match info.weak {
            Some(read) => self.release_weak_cell_ptr(Operand::Copy(Place::local(l)), read),
            None => self.release_cell_ptr(Operand::Copy(Place::local(l)), ty),
        }
    }

    /// Release one reference to the cell `ptr` holding a value of type `ty`.
    pub(super) fn release_cell_ptr(&mut self, ptr: Operand, ty: hir::TyId) {
        self.release_cell_as(ptr, ty, false);
    }

    /// Release one reference to the cell `ptr` of a `weak` variable of read type `read`, which
    /// holds its target's slot: the last one gives the slot up (weak_captures.rs).
    pub(super) fn release_weak_cell_ptr(&mut self, ptr: Operand, read: hir::TyId) {
        self.release_cell_as(ptr, read, true);
    }

    fn release_cell_as(&mut self, ptr: Operand, ty: hir::TyId, weak_var: bool) {
        let vt = self.cx.ty(ty);
        let q = ptr.clone();
        self.cell_check(CellCheck::Use, vec![ptr.clone()]);
        let weak = self.cx.boxing.weak_envs.get();
        if !weak_var {
            self.held_by_cell(ptr.clone(), ty);
            if self.cx.cycle_cell(ty) {
                return self.release_tracked_cell(ptr, ty);
            }
        }
        self.release_as(ptr.clone(), weak, |lw| {
            let p = lw.operand_place(q.clone(), Ty::Ptr);
            let value = super::operand::proj(&p, crate::vir::Proj::Deref(vt));
            match weak_var {
                true => lw.weak_field_drop(value, ty),
                false => lw.drop_glue(value, ty),
            }
            lw.cell_check(CellCheck::Free, vec![q.clone()]);
            lw.counted_free(q, vt);
        });
    }

    /// Is the function's reference to the cell `ptr`, of a value of type `ty`, the only one?
    pub(super) fn cell_is_unique(&mut self, ptr: Operand, ty: hir::TyId) -> Operand {
        if !self.cx.cycle_cell(ty) {
            return self.count_is_one(ptr);
        }
        let word = Operand::Copy(self.count_place(ptr));
        self.tracked_unique(word, false)
    }

    /// One more reference to the cell `ptr`.
    pub(super) fn retain_cell(&mut self, ptr: Operand) {
        self.cell_check(CellCheck::Use, vec![ptr.clone()]);
        self.retain(ptr);
    }

    /// Do cell checks report anything here (module docs)?
    fn cells_checked(&self) -> bool {
        self.cx.cell_checks && !self.dead() && self.std_cells()
    }

    /// Report `c` on the cell `args[0]` (for [`CellCheck::Copy`], the copy and its source) to the
    /// executor in Velt's check (module docs); nothing when [`Self::cells_checked`] is false.
    pub(super) fn cell_check(&mut self, c: CellCheck, args: Vec<Operand>) {
        if !self.cells_checked() {
            return;
        }
        match (c, args.as_slice()) {
            (CellCheck::Copy, [cell, from]) => {
                let (cell, from) = (self.as_usize(cell.clone()), self.as_usize(from.clone()));
                hooks::sched_cell_copy(self, ty::USize::arg(cell), ty::USize::arg(from)).emit(self);
            }
            (CellCheck::Use | CellCheck::Give | CellCheck::Free, [cell]) => {
                let cell = ty::USize::arg(self.as_usize(cell.clone()));
                match c {
                    CellCheck::Use => hooks::sched_cell_use(self, cell).emit(self),
                    CellCheck::Give => hooks::sched_cell_give(self, cell).emit(self),
                    _ => hooks::sched_cell_free(self, cell).emit(self),
                };
            }
            _ => super::ice("a cell check with other arguments"),
        }
    }

    /// Report that a call starts (`on`), or is over, whose promise goes to another task with what the
    /// call was given: the call's copies of these cells are made here, and are that task's.
    pub(super) fn cell_check_handing(&mut self, on: bool) {
        if self.cells_checked() {
            hooks::sched_cell_handing(self, ty::U8::arg(cint(i128::from(on), Ty::U8))).emit(self);
        }
    }

    /// Report that this thread holds a lock whose callback it runs (`on`), or is about to release it:
    /// what the lock leads to belongs to whichever task has it.
    pub(super) fn cell_check_locked(&mut self, on: bool) {
        if self.cells_checked() {
            hooks::sched_cell_locked(self, ty::U8::arg(cint(i128::from(on), Ty::U8))).emit(self);
        }
    }

    /// Says that a call starts whose promise goes to another task with what the call was given: to the
    /// check above, and where a promise may be among that (`promises`) to the first share of one, which
    /// the call takes for the task and not for this one (std's sched_share.velt).
    pub(super) fn call_handing(&mut self, promises: bool) {
        self.cell_check_handing(true);
        if promises && !self.dead() {
            self.spawning.handing = true;
            self.set_handing(1);
        }
    }

    /// The calls [`Self::call_handing`] told of are made, and what they were given is released.
    pub(super) fn call_handed(&mut self) {
        self.cell_check_handing(false);
        if std::mem::take(&mut self.spawning.handing) && !self.dead() {
            self.set_handing(0);
        }
    }

    fn set_handing(&mut self, on: i128) {
        let id = crate::tls::stable_id(crate::tls::CALL_HANDING_SLOT);
        let (bits, init) = (32, 0);
        self.tls_call(TlsCall::Set { id, bits, init }, vec![cint(on, Ty::U32)]);
    }

    /// Report the new cell `ptr` of variable `name` to the executor in Velt's check.
    fn cell_check_new(&mut self, ptr: Operand, name: Option<&str>) {
        if !self.cells_checked() {
            return;
        }
        let name = self.str_lit(name.unwrap_or("?"));
        let at = self.operand_addr(name, Ty::Agg(crate::vir::STR_AGG));
        let ptr = self.as_usize(ptr);
        hooks::sched_cell_new(self, ty::USize::arg(ptr), ty::Str::arg(at)).emit(self);
    }

    /// A param that is a cell: its incoming value moves (or, when borrowed, is shared) into a
    /// new cell, which the function owns from here on.
    pub(super) fn box_param(&mut self, f: &FnDef, p: &hir::Param) {
        let i = p.local.0 as usize;
        if !f.body.locals[i].boxed || self.info[i].vir.is_none() {
            return;
        }
        let ty = self.info[i].ty;
        let vt = self.cx.ty(ty);
        self.note_made_in_read(ty);
        let v = Operand::Copy(self.local_place(p.local));
        let v = match p.mode {
            PassMode::Borrow | PassMode::BorrowMut => self.share_value(v, ty),
            // An async function's or generator's state holds a share already.
            PassMode::Copy if !self.info[i].droppable => self.capture_copy(v, ty),
            PassMode::Copy | PassMode::Owned => v,
        };
        let v = Operand::Copy(Place::local(self.copy_to_temp(v, vt)));
        let cell = self.new_local(Ty::Ptr, Some(f.body.locals[i].name.clone()));
        let c = self.counted_alloc(vt);
        self.cell_check_new(c.clone(), Some(&f.body.locals[i].name.clone()));
        self.assign(Place::local(cell), crate::vir::Rvalue::Use(c));
        let info = &mut self.info[i];
        info.vir = Some(cell);
        info.indirect = true;
        info.droppable = true;
        info.cell = true;
        info.in_cell = true;
        let p = self.local_place(p.local);
        self.store(p, v);
    }
}
