//! An adapter a call only borrows needs no object (#6778). Sema makes a function value fit another
//! function type by wrapping it, `{ const f = value; (p…) => f(p…) }` (`hir::Program::
//! fn_wrappers`): where a parameter may get a function that throws, each caller passing one that
//! can't makes such a wrapper at each call. The wrapper owns `f`, so its environment was a counted
//! one on the heap.
//!
//! Passed as a borrowed argument it lives in the caller's frame instead, as a closure literal
//! written there does ([`FnLower::borrowed_arg`]). The function it wraps stays the caller's: its
//! environment refers to it and has no drop entry, and what a callee keeps is a heap copy
//! (`Work::EnvClone`) with a share of the function. A `const` or a parameter nothing assigns keeps
//! its value through the call, so it is not counted for it either.

use velt_sema::hir::{self, DefId, PassMode, TyId, UseMode};

use crate::lower::closure::fn_wrappers::Wrapper;
use crate::lower::operand::proj;
use crate::lower::FnLower;
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The borrowed argument `a` when it is an adapter (module docs), its environment in this
    /// frame; `None` for anything else.
    pub(super) fn lent_adapter(&mut self, a: &hir::Expr) -> Option<Operand> {
        let hir::ExprKind::Block(b) = &a.kind else {
            return None;
        };
        let (def, wrapped) = self.adapter_of(b)?;
        let from = unshared(wrapped);
        let moved = matches!(from.kind, hir::ExprKind::Local(_, UseMode::Move));
        let held = match self.fixed_local(from) && !moved {
            // Copied out of its place: the variable stays as it is until the call is over.
            true => self.expr(from),
            // Also a variable read for the last time, which gives its value away: this frame owns
            // it until the call is over.
            false => self.own_consumed(wrapped),
        };
        if self.dead() {
            return Some(held);
        }
        self.lent_capture = Some(held);
        let out = self.closure_value(def, b.value.as_ref()?.ty, true);
        self.lent_capture = None;
        Some(out)
    }

    /// Fills the owned captures `caps` (field, mode, type) of `dst`, a copy of environment `src` of
    /// closure `def`. The function a wrapper stands for stays the one it is: the copy a callee keeps
    /// of a wrapper in its caller's frame, which has no drop entry, refers to it, as the wrapper
    /// does. A counted one is copied for another task (`shared(...)`), whose copy holds a function
    /// of its own.
    pub(super) fn clone_captures(
        &mut self,
        def: DefId,
        src: &Place,
        dst: &Place,
        caps: &[(u32, PassMode, TyId)],
    ) {
        let owned = || caps.iter().filter(|c| c.1 == PassMode::Owned);
        let done = self.new_block();
        if let Some(Wrapper::Captured) = self.cx.fn_wrapper(def) {
            let (lent, counted) = (self.new_block(), self.new_block());
            let drops = Rvalue::Use(Operand::Copy(proj(src, Proj::Field(0))));
            let drops = self.rvalue_temp(Ty::Ptr, drops);
            let is = self.non_null(drops);
            self.branch(is, counted, lent);
            self.switch_to(lent);
            for &(field, _, ty) in owned() {
                let held = Operand::Copy(proj(src, Proj::Field(field)));
                let held = self.share_value(held, ty);
                self.assign(proj(dst, Proj::Field(field)), Rvalue::Use(held));
            }
            self.goto(done);
            self.switch_to(counted);
        }
        for &(field, _, ty) in owned() {
            self.clone_into(
                proj(src, Proj::Field(field)),
                proj(dst, Proj::Field(field)),
                ty,
            );
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// The adapter block `b` makes and the function value it wraps, its one capture.
    fn adapter_of<'e>(&self, b: &'e hir::Block) -> Option<(DefId, &'e hir::Expr)> {
        let [hir::Stmt {
            kind:
                hir::StmtKind::Let {
                    local,
                    init: Some(init),
                },
            ..
        }] = &b.stmts[..]
        else {
            return None;
        };
        let hir::ExprKind::Closure(def) = b.value.as_ref()?.kind else {
            return None;
        };
        // One that wraps a function value captures it by move, and nothing else.
        let Some(Wrapper::Captured) = self.cx.fn_wrapper(def) else {
            return None;
        };
        let info = &self.info[local.0 as usize];
        let plain = !info.cell && !info.in_cell && info.weak.is_none();
        let its_own = matches!(&self.cx.fn_def(def).captures[..], [c] if c.outer == *local);
        (plain && its_own).then_some((def, init))
    }
}

/// `e` without the share a variable that is still used is read with.
fn unshared(e: &hir::Expr) -> &hir::Expr {
    match &e.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } if args.len() == 1 => unshared(&args[0]),
        _ => e,
    }
}
