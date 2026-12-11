//! `Object.assign` from a record view whose source is a proxy (record_view.rs; std's
//! `RECORD_EXTEND`): Node lists the source's own keys with its `ownKeys` trap alone, then reads
//! each key's descriptor just before its value. `recordViewKeys(r, true)` and
//! `recordViewHas(r, k, true)` do that for a proxy source by calling its trap methods (as
//! `record_view_symbol` does for a symbol key), and what any other source is by the hooks of
//! `Object.keys` and `Object.hasOwn`, whose descriptor reads nothing can see.

use velt_sema::hir::{self, TyId};

use super::any_proxy::ProxyKey;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::FnLower;
use crate::vir::{BinOp, BlockId, Local, Operand, Place, Proj, Rvalue, Ty};

/// Is `e` the literal `true` (the flags std passes the two intrinsics)?
pub(super) fn literal_true(e: Option<&hir::Expr>) -> bool {
    matches!(
        e.map(|e| &e.kind),
        Some(hir::ExprKind::Lit(hir::Lit::Bool(true)))
    )
}

impl FnLower<'_, '_> {
    /// Where the source of the view of type `rty` at `r` is a proxy: its `ownKeys` trap's string
    /// keys into `out`, then on to `join`. The current block goes on with any other source.
    pub(super) fn view_own_keys(&mut self, r: &Place, rty: TyId, out: &Place, join: BlockId) {
        let Some((data, pty, other)) = self.view_proxy(r, rty) else {
            return;
        };
        let any = self.cx.any_ty();
        let at = self.cx.ty(any);
        let got = Place::local(self.temp(at));
        let name = velt_common::std_key!(proxy_own_keys);
        if !self.proxy_invoke(name, data, pty, vec![], &got) {
            super::ice("the `Proxy` class without its `ownKeys` method");
        }
        let keys = ty::Any::arg(self.addr(got.clone()));
        hooks::record_view_string_keys(self, keys).emit_end_to(self, out.clone());
        self.drop_glue(got, any);
        self.goto(join);
        self.switch_to(other);
    }

    /// Where the source of the view of type `rty` at `r` is a proxy: whether its
    /// `getOwnPropertyDescriptor` trap answers an enumerable property for the key at `kp` (a
    /// string) into `out`, then on to `join`. The current block goes on with any other source.
    pub(super) fn view_enumerable(
        &mut self,
        r: &Place,
        rty: TyId,
        kp: &Place,
        out: &Place,
        join: BlockId,
    ) {
        let Some((data, pty, other)) = self.view_proxy(r, rty) else {
            return;
        };
        let any = self.cx.any_ty();
        let at = self.cx.ty(any);
        let addr = self.addr(kp.clone());
        let k = self.copy_to_temp(addr, Ty::Ptr);
        let key = self.proxy_key(ProxyKey::Str(k));
        let got = Place::local(self.temp(at));
        let name = velt_common::std_key!(proxy_get_own_property_descriptor);
        if !self.proxy_invoke(name, data, pty, vec![(key, any)], &got) {
            super::ice("the `Proxy` class without its `getOwnPropertyDescriptor` method");
        }
        let d = ty::Any::arg(self.addr(got.clone()));
        hooks::record_view_enumerable(self, d).emit_end_to(self, out.clone());
        self.drop_glue(got, any);
        self.goto(join);
        self.switch_to(other);
    }

    /// In a program with proxies: a branch on whether the source of the view at `r` is one,
    /// the current block left in the proxy's arm, with the `Proxy` object's data pointer and
    /// type and the other arm's block. `None` (no code) in a program without proxies.
    fn view_proxy(&mut self, r: &Place, rty: TyId) -> Option<(Local, TyId, BlockId)> {
        let (Some(sty), Some(_)) = (self.cx.view_source_ty(), self.cx.boxing.proxy_class) else {
            return None;
        };
        let target = self.view_target(r, rty, sty);
        let table = self.proxy_table();
        let desc = Operand::Copy(proj(&target, Proj::Field(1)));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let data = self.copy_to_temp(Operand::Copy(proj(&target, Proj::Field(0))), Ty::Ptr);
        Some((data, self.cx.proxy_class_ty(), no))
    }
}
