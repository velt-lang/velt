//! std's `ClientGoneError` (std/net/http/client_gone.velt), what a server's write fails with once the
//! client left. Uncaught in a task or a started promise it ends only that, without a report: a
//! rejection nobody claims is asked for its class before it is reported (start.rs
//! `build_unclaimed`), and a detached task whose error may be one keeps its slot for that (spawn.rs).
//! Every other uncaught error ends the program.

use velt_sema::hir::{DefId, TyId, TyKind};

use crate::lower::{Cx, FnLower};
use crate::vir::{Const, Operand, Place, Rvalue, Ty};

impl Cx<'_> {
    /// The class, where the program loads it.
    fn client_gone(&self) -> Option<DefId> {
        self.std_hook_if_loaded(velt_common::std_item!(
            net_http_client_gone,
            "ClientGoneError"
        ))
    }

    /// Can an error of type `err` be a `ClientGoneError`: is it one, a class it extends, an `any`, or
    /// a union with one of these?
    pub(super) fn may_be_client_gone(&mut self, err: TyId) -> bool {
        let Some(class) = self.client_gone() else {
            return false;
        };
        if self.is_dynamic(err) {
            return true;
        }
        if self.is_union(err) {
            let TyKind::Adt(d, _) = self.kind(err) else {
                return false;
            };
            let n = self.enum_def(d).variants.len() as u32;
            return (0..n).any(|k| {
                let m = self.variant_tys(err, k)[0];
                self.may_be_client_gone(m)
            });
        }
        let TyKind::Adt(d, _) = self.kind(err) else {
            return false;
        };
        self.is_class(err) && (class == d || self.extends(class, d) || self.extends(d, class))
    }
}

impl FnLower<'_, '_> {
    /// Whether the error at `ep` (of type `err`) is a `ClientGoneError`, as a `bool`; `None` where it
    /// can't be one.
    pub(super) fn client_gone_test(&mut self, ep: &Place, err: TyId) -> Option<Operand> {
        if !self.cx.may_be_client_gone(err) {
            return None;
        }
        let class = self.cx.client_gone()?;
        if !self.cx.is_union(err) {
            return Some(self.any_instance_test(ep, err, class));
        }
        let is = Place::local(self.temp(Ty::Bool));
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        self.assign(is.clone(), Rvalue::Use(no));
        let done = self.new_block();
        self.for_each_member(ep, err, |lw, payload, m| {
            if lw.cx.may_be_client_gone(m) {
                let vt = lw.cx.ty(m);
                let p = Place::local(lw.copy_to_temp(payload, vt));
                if let Some(t) = lw.client_gone_test(&p, m) {
                    lw.assign(is.clone(), Rvalue::Use(t));
                }
            }
            lw.goto(done);
        });
        self.switch_to(done);
        Some(Operand::Copy(is))
    }
}
