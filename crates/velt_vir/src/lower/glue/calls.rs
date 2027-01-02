//! What the glue's bodies are made with: the value behind a parameter, a call of another glue
//! function, and a branch that skips one.

use velt_sema::hir::{TyId, TyKind};

use super::super::{cint, unit, FnLower, Work};
use super::Glue;
use crate::vir::{self, Operand, Place, Proj, Ty};

impl FnLower<'_, '_> {
    /// `*p` for a glue pointer param `p` to a value of concrete type `ty`.
    pub(in crate::lower) fn deref_param(&mut self, p: vir::Local, ty: TyId) -> Place {
        let vt = self.cx.ty(ty);
        Place {
            local: p,
            proj: [Proj::Deref(vt)].into(),
        }
    }

    /// Deep-copy the value at `src` into (uninitialized) `dst`.
    pub(in crate::lower) fn clone_into(&mut self, src: Place, dst: Place, ty: TyId) {
        if !self.cx.needs_drop(ty) {
            if self.cx.ty(ty) != Ty::Unit {
                self.assign(dst, vir::Rvalue::Use(Operand::Copy(src)));
            }
            return;
        }
        let (s, d) = (self.addr(src), self.addr(dst));
        // In an instance shared by shape, a placeholder is a string when its representative is
        // (they share alike, shape/key.rs); anything else is copied by each type's own glue.
        match self.cx.kind(self.cx.ph_rep(ty)) {
            TyKind::Str => self.str_clone_at(s, d),
            _ => {
                let f = self.cx.func_direct(Work::Glue(Glue::Clone, ty), self.mode);
                self.call(vir::Callee::Func(f), vec![s, d], None, false);
            }
        }
    }

    /// Call glue `g` for `ty` with `args`, storing a non-Unit result in a fresh temp.
    pub(in crate::lower) fn call_glue(&mut self, g: Glue, ty: TyId, args: Vec<Operand>) -> Operand {
        if matches!(
            g,
            Glue::Eq
                | Glue::Same
                | Glue::SameValue
                | Glue::KeySame
                | Glue::Hash
                | Glue::BitsEq
                | Glue::BitsHash
                | Glue::HashBySecret
                | Glue::BitsHashBySecret
                | Glue::DataBitsEq
                | Glue::DataBitsHash
        ) {
            self.note_fn_compared_in(ty);
        }
        let f = self.cx.func_direct(Work::Glue(g, ty), self.mode);
        match g.sig().1 {
            Ty::Unit => {
                self.call(vir::Callee::Func(f), args, None, false);
                unit()
            }
            r => {
                let d = self.temp(r);
                self.call(vir::Callee::Func(f), args, Some(Place::local(d)), false);
                Operand::Copy(Place::local(d))
            }
        }
    }

    /// Call a function pointer obtained from a dispatcher.
    pub(in crate::lower) fn call_entry(
        &mut self,
        f: Operand,
        args: Vec<Operand>,
        params: Vec<Ty>,
        ret: Ty,
    ) -> Operand {
        let callee = vir::Callee::ptr(f, params, ret);
        match ret {
            Ty::Unit => {
                self.call(callee, args, None, false);
                unit()
            }
            r => {
                let d = self.temp(r);
                self.call(callee, args, Some(Place::local(d)), false);
                Operand::Copy(Place::local(d))
            }
        }
    }

    /// Branch: continue in a fresh block when `cond` holds, else jump to `skip`.
    pub(in crate::lower) fn when(&mut self, cond: Operand, skip: vir::BlockId) {
        let then = self.new_block();
        self.branch(cond, then, skip);
        self.switch_to(then);
    }

    /// `ptr != null` as a Bool operand.
    pub(in crate::lower) fn non_null(&mut self, p: Operand) -> Operand {
        self.rvalue_temp(
            Ty::Bool,
            vir::Rvalue::Binary(vir::BinOp::Ne, p, cint(0, Ty::Ptr)),
        )
    }
}
