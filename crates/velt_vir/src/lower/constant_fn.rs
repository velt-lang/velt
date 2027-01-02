//! A module-level constant that is evaluated at each use (expr.rs `global`): written there in most
//! programs, a call of a function of its own for `velt dev` where it makes an object or calls
//! something. An edit of it then changes that function alone, and not each function that uses it,
//! `main` among them, which has run and can't be replaced.

use velt_sema::hir;

use super::flags::FlagScan;
use super::{Cx, FnLower, ScopeKind, Work};
use crate::vir::{self, Function, Operand, Place, Rvalue, Terminator, Ty};

/// Does initializer `init` have locals of its own (`[...FEW]`'s array while it is filled)? They
/// are numbered from 0, so it can't be lowered in the middle of a function that has others.
pub(super) fn has_locals(init: &hir::Expr) -> bool {
    let mut found = false;
    super::module_state::walk_expr_all(init, &mut |e: &hir::Expr| {
        found |= matches!(e.kind, hir::ExprKind::Local(..));
    });
    found
}

impl Cx<'_> {
    /// Is constant `g`, no slot and no C constant, a function of its own?
    pub(super) fn is_constant_fn(&self, g: &hir::GlobalDef) -> bool {
        self.jit && !g.name.starts_with("std/") && g.is_made()
    }
}

impl FnLower<'_, '_> {
    /// The value of constant `d`, which is a function of its own ([`Cx::is_constant_fn`]).
    pub(super) fn call_constant(&mut self, d: hir::DefId, g: &hir::GlobalDef) -> Operand {
        let gty = self.cx.canon(g.ty);
        let vt = self.cx.ty(gty);
        let out = self.new_local(vt, None);
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(Place::local(out)));
        let f = self.cx.func(Work::Constant(d));
        self.call(vir::Callee::Func(f), vec![at], None, false);
        if self.cx.tracked(gty) {
            self.own_temp(out, gty);
        }
        Operand::Copy(Place::local(out))
    }

    /// `(out: ptr)`: makes the value of constant `d` at `out` (`Work::Constant`).
    pub(super) fn build_constant(cx: &mut Cx<'_>, d: hir::DefId) -> Function {
        let hir::Def::Global(g) = cx.hir.def(d) else {
            super::ice("a constant is not a global")
        };
        let mut lw = FnLower::bare(cx, vec![]);
        lw.init_locals = Some(0);
        lw.init_flagged = match velt_sema::rebase_detached_locals(&g.init, 0) {
            Some((_, n)) => FlagScan::flagged_in(lw.cx.hir, &g.init, n as usize),
            None => vec![],
        };
        let out = lw.new_local(Ty::Ptr, Some("out".into()));
        lw.push_scope(ScopeKind::Block);
        let gty = lw.cx.canon(g.ty);
        let v = lw.consume(&g.init);
        let v = lw.detach(v, gty);
        if !lw.dead() {
            let at = lw.deref_param(out, gty);
            lw.store(at, v);
        }
        lw.pop_scope();
        lw.terminate(Terminator::Return(super::unit()));
        lw.finish(crate::mangle::mangle(&g.name), vec![Ty::Ptr], Ty::Unit)
    }
}
