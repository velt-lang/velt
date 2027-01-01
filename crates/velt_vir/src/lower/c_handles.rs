//! `NativeHandle<T>` arguments of C calls (#2187 step 6, docs/internals/design/c-ffi.md "Native
//! objects"; sema `body/expr/native_handle_args.rs` lets one stand for a `Ptr<T>` parameter). The
//! call passes the handle's pointer under a reference: once every argument is evaluated (one of
//! them may throw, and a handle entered before would then never be left), each handle is entered
//! in order (std/ffi/native_handle.velt `handleEnter`: its pointer, or 0 when it was closed), and
//! left after the call (`handleLeave`, whose last leave of a closed handle releases its object).
//! A closed one leaves those entered before it and throws `HandleClosed` (`handleClosed`).

use velt_sema::hir::{self, TyId, TyKind};

use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

const HANDLE_ENTER: &str = velt_common::std_hook!(ffi_handle_enter);
const HANDLE_LEAVE: &str = velt_common::std_hook!(ffi_handle_leave);
const HANDLES_LEAVE: &str = velt_common::std_hook!(ffi_handles_leave);
const HANDLE_CLOSED: &str = velt_common::std_hook!(ffi_handle_closed);

/// std's `NativeHandle` (std/ffi/native_handle.velt).
const NATIVE_HANDLE: &str = velt_common::std_item!(ffi_native_handle, "NativeHandle");

impl FnLower<'_, '_> {
    /// Is `t` a `NativeHandle<T>`?
    fn is_native_handle(&mut self, t: TyId) -> bool {
        let t = self.sub(t);
        match self.cx.kind(t) {
            TyKind::Adt(d, _) => self.cx.adt_def(d).name == NATIVE_HANDLE,
            _ => false,
        }
    }

    /// The block of argument `a` when it is a `NativeHandle` (evaluated: the handle itself stays
    /// alive for the statement), else `None` (nothing evaluated).
    pub(super) fn handle_arg(&mut self, a: &hir::Expr) -> Option<Operand> {
        if !self.is_native_handle(a.ty) {
            return None;
        }
        let v = self.expr(a);
        let obj = self.operand_place(v, Ty::Ptr);
        let t = self.sub(a.ty);
        let (field, _) = self.class_field(&obj, t, "block");
        Some(self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(field))))
    }

    /// Enters the handles of `blocks`, in order: their pointers. A closed one (0) leaves those
    /// entered before it and throws `HandleClosed`.
    pub(super) fn enter_handles(&mut self, blocks: &[Operand]) -> Vec<Operand> {
        if blocks.is_empty() {
            return vec![];
        }
        let enter = self.ffi_hook(HANDLE_ENTER);
        let mut ptrs = vec![];
        for (k, b) in blocks.iter().enumerate() {
            let p = self.call_def(enter, vec![], vec![b.clone()], &[]);
            let p = self.rvalue_temp(Ty::U64, Rvalue::Use(p));
            let closed = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, p.clone(), cint(0, Ty::U64)),
            );
            let (bad, ok) = (self.new_block(), self.new_block());
            self.branch(closed, bad, ok);
            self.switch_to(bad);
            self.leave_handles(&blocks[..k]);
            let throw = self.ffi_hook(HANDLE_CLOSED);
            self.call_def(throw, vec![], vec![], &[]);
            self.terminate(Terminator::Unreachable);
            self.switch_to(ok);
            ptrs.push(self.rvalue_temp(Ty::Ptr, Rvalue::Cast(p, Ty::Ptr)));
        }
        ptrs
    }

    /// Leaves the handles of `blocks` after their call. A release may throw, and the other handles are
    /// left all the same: std does it for several.
    pub(super) fn leave_handles(&mut self, blocks: &[Operand]) {
        match blocks {
            [] => {}
            [one] => {
                let leave = self.ffi_hook(HANDLE_LEAVE);
                self.call_def(leave, vec![], vec![one.clone()], &[]);
            }
            several => {
                let leave = self.ffi_hook(HANDLES_LEAVE);
                let words = self.words_slot(&vec![Ty::U64; several.len()]);
                for (k, b) in several.iter().enumerate() {
                    let word = proj(&Place::local(words), Proj::Field(k as u32));
                    self.assign(word, Rvalue::Use(b.clone()));
                }
                let at = self.addr(Place::local(words));
                let at = self.rvalue_temp(Ty::U64, Rvalue::Cast(at, Ty::U64));
                let n = cint(several.len() as i128, Ty::U64);
                self.call_def(leave, vec![], vec![at, n], &[]);
            }
        }
    }
}
