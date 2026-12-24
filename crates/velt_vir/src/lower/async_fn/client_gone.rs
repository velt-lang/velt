//! What a client does to a server's task: std's `ClientGoneError` (std/net/http/client_gone.velt), which
//! a server's write or its read of a request's body fails with once the client left or sent what is
//! no body, and `BodyTooLarge` (std/net/http/body_too_large.velt). Uncaught in a task or a started
//! promise these end only that, without a report: a rejection nobody claims is asked for its class
//! before it is reported (start.rs `build_unclaimed`, and value.rs `build_value_poll` for a detached
//! task, which has no slot). Every other uncaught error ends the program.

use velt_sema::hir::{DefId, TyId, TyKind};

use crate::lower::{Cx, FnLower};
use crate::vir::{Const, Operand, Place, Rvalue, Ty};

impl Cx<'_> {
    /// The classes, where the program loads them.
    fn client_errors(&self) -> [Option<DefId>; 2] {
        [
            self.std_hook_if_loaded(velt_common::std_item!(
                net_http_client_gone,
                "ClientGoneError"
            )),
            self.std_hook_if_loaded(velt_common::std_item!(
                net_http_body_too_large,
                "BodyTooLarge"
            )),
        ]
    }

    /// Can an error of type `err` be one of the classes: is it one, a class one extends, an `any`, or
    /// a union with one of these?
    pub(super) fn may_be_client_gone(&mut self, err: TyId) -> bool {
        self.client_errors()
            .into_iter()
            .flatten()
            .any(|class| self.may_be(err, class))
    }

    fn may_be(&mut self, err: TyId, class: DefId) -> bool {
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
                self.may_be(m, class)
            });
        }
        let TyKind::Adt(d, _) = self.kind(err) else {
            return false;
        };
        self.is_class(err) && (class == d || self.extends(class, d) || self.extends(d, class))
    }
}

impl FnLower<'_, '_> {
    /// Whether the error at `ep` (of type `err`) is one of the classes, as a `bool`; `None` where it
    /// can't be one.
    pub(super) fn client_gone_test(&mut self, ep: &Place, err: TyId) -> Option<Operand> {
        if !self.cx.may_be_client_gone(err) {
            return None;
        }
        let is = Place::local(self.temp(Ty::Bool));
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        self.assign(is.clone(), Rvalue::Use(no));
        let done = self.new_block();
        if self.cx.is_union(err) {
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
        } else {
            for class in self.cx.client_errors().into_iter().flatten() {
                if !self.cx.may_be(err, class) {
                    continue;
                }
                let (hit, next) = (self.new_block(), self.new_block());
                let t = self.any_instance_test(ep, err, class);
                self.branch(t, hit, next);
                self.switch_to(hit);
                let yes = Operand::Const(Const::Bool(true), Ty::Bool);
                self.assign(is.clone(), Rvalue::Use(yes));
                self.goto(done);
                self.switch_to(next);
            }
            self.goto(done);
        }
        self.switch_to(done);
        Some(Operand::Copy(is))
    }
}
