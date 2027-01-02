//! The `Copy` params a function's body changes or gives another value.

use velt_sema::hir::{self, FnDef, PassMode};

use super::FnLower;
use crate::vir::{Operand, Place, Proj, Rvalue};

impl FnLower<'_, '_> {
    /// A Copy aggregate param the body modifies gets its own copy: calls through the borrow ABI
    /// (function values, vtables) pass a pointer to the caller's value, which must not change.
    /// (Not for `Mutex.with` callbacks, which write the locked value on purpose, nor for a
    /// captured cell: its local is the cell pointer, which a closure made here captures in turn
    /// and through which every write must go, #3853 #3973.)
    pub(super) fn copy_modified_param(&mut self, f: &FnDef, p: &hir::Param) {
        let l = p.local.0 as usize;
        if p.mode != PassMode::Copy || !f.body.locals[l].mutable || self.info[l].in_cell {
            return;
        }
        // A tuple the body changes is the caller's tuple in JavaScript: its type is counted once
        // the program also writes it (boxing/tuples.rs), and the param then points to it. (The
        // caller records nothing for a `Copy` argument, call.rs `lower_args`.)
        let info = &self.info[l];
        let ty = info.ty;
        self.cx.note_tuple_copy(ty);
        let (Some(ptr), true) = (info.vir, info.indirect) else {
            return;
        };
        let vt = self.cx.ty(ty);
        let copy = self.new_local(vt, Some(f.body.locals[l].name.clone()));
        let src = Place {
            local: ptr,
            proj: [Proj::Deref(vt)].into(),
        };
        self.assign(Place::local(copy), Rvalue::Use(Operand::Copy(src)));
        self.info[l].vir = Some(copy);
        self.info[l].indirect = false;
    }

    /// A `Copy` param with a counted tuple in it that the body gives another value: the function
    /// owns what the variable holds (a share of the caller's, then what it is given), which each
    /// assignment releases. One it only reads or changes in place is lent.
    pub(super) fn own_assigned_param(&mut self, p: &hir::Param) {
        let i = p.local.0 as usize;
        let (ty, held) = (self.info[i].ty, self.info[i].vir);
        if p.mode != PassMode::Copy || self.info[i].in_cell || !self.cx.needs_drop(ty) {
            return;
        }
        let Some(l) = held else { return };
        let v = self.share_value(Operand::Copy(Place::local(l)), ty);
        self.assign(Place::local(l), Rvalue::Use(v));
        self.info[i].droppable = true;
    }
}
