//! The methods of an object type's implementation of an interface that return a promise
//! (`crate::object_ifaces`): what the object's function throws and rejects with, and the promise a
//! call through the interface gets.

use crate::ctx::Ctx;
use crate::defs::IfaceMethod;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The result of method `m` as a call through the interface sees it: a promise rejects with
    /// what the interface's method may (`collect::sigs::promise_throws` takes it off the
    /// result), as the result of a class's method that implements it does.
    pub(crate) fn slot_ret(&mut self, m: &IfaceMethod, full: &[TyId]) -> TyId {
        let ret = self.subst(m.ret, full);
        let promise = self.ty.promise_payload(m.ret).is_some();
        let throws = m.throws.and_then(|t| t.ty).filter(|_| promise);
        match (self.ty.promise_payload(ret), throws) {
            (Some(v), Some(e)) => {
                let e = self.subst(e, full);
                self.ty.promise_rejecting(v, e)
            }
            _ => ret,
        }
    }

    /// May the function of type `f` fill method `m` with what it throws and rejects with, where
    /// the method returns a promise? A call through the interface throws nothing then: the
    /// promise rejects (`throws::groups` `Group::promise`). So the errors go to the `Promise<T>`
    /// the interface's method is written with (`throws::promise_sites`), as those of a class
    /// that implements it do, and the program is checked again. What the function itself throws,
    /// from its calls through `any`, ends the program there, as such a method's does
    /// (`throws::conventions`); one that throws another error can't be such a method.
    pub(crate) fn slot_rejects(&mut self, f: TyId, m: &IfaceMethod, full: &[TyId]) -> bool {
        // (With one error type for all the slot itself says whether it throws, velt_vir can_throw/.)
        if self.ty.promise_payload(m.ret).is_none() || self.ty.table.one_error.is_some() {
            return true;
        }
        let TyKind::FnPtr { ret, throws, .. } = *self.ty.kind(f) else {
            return true;
        };
        let never = self.ty.never;
        // An error-set variable is what it holds in the next check (`seed_site_with`).
        let known = !self.no_errors(throws) && !self.mentions_err_var(throws);
        if known && Some(throws) != self.any_type() {
            return false;
        }
        let want = self.slot_ret(m, full);
        let allowed = self.ty.promise_error(want);
        let rejects = self.ty.promise_error(ret);
        let mut taken = true;
        for e in [rejects, Some(throws)].into_iter().flatten() {
            if e == never || self.error_outside(allowed, Some(e)).is_none() {
                continue;
            }
            let site = self.written_promise_site(m.span, m.ret);
            taken &= site.is_some_and(|s| self.seed_site_with(s, e));
        }
        // Not taken: a promise that rejects converts through `any` below, one more error can't.
        taken || self.no_errors(throws)
    }

    /// Does a promise of type `from`, a method's result, convert through `any` to the promise
    /// type `to`? It may reject where the interface's says nothing of it (`() => load()`), and what
    /// it resolves to converts as a result does.
    pub(crate) fn promise_via_any(&self, from: TyId, to: TyId) -> bool {
        match (self.ty.kind(from), self.ty.kind(to)) {
            (TyKind::Promise(a, _), TyKind::Promise(b, _)) => {
                a == b || self.converts_via_any(*a, *b)
            }
            _ => false,
        }
    }
}
