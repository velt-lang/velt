//! A function with properties as one whose call can't be made (sema's `never_call`, sigx's
//! `Ref<A, R>` as `Ref<never, unknown>`) in `AnyTo`: an `any` holding a callable object type of
//! the same fields is that one object, as the static conversion (an `Upcast`, expr.rs
//! `callable_retyped`) makes it. A read-only view of a tuple reads such an element this way
//! (#5373), so `===` holds and property writes are shared, as in Node.
//!
//! Which types those are is known once every value that becomes an `any` is lowered: the tests
//! are a late glue (`Cx::late_glue`), `Glue::AnyNeverCall`.

use velt_sema::hir::{Def, TyId, TyKind};

use crate::lower::glue::{Glue, VtableKey};
use crate::lower::operand::proj;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Callee, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// Is `ty` a callable object type whose call takes only `never`?
    pub(in crate::lower) fn never_call(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(ty) else {
            return false;
        };
        let callable = matches!(self.hir.def(d), Def::Adt(a)
            if a.fields.first().is_some_and(|f| f.name == "#call"));
        callable && (self.adt_field_tys(ty).first()).is_some_and(|&f| self.takes_only_never(f))
    }

    /// Is `ty` a function type, or a callable object type of one, whose rest parameter is `never`?
    pub(in crate::lower) fn rest_of_never(&mut self, ty: TyId) -> bool {
        let f = match self.never_call(ty) {
            true => self.adt_field_tys(ty)[0],
            false => ty,
        };
        matches!(self.kind(f), TyKind::FnPtr { params, rest: true, .. }
            if params.last().is_some_and(|&p| matches!(self.kind(p), TyKind::Never)))
    }

    /// Is `f` a function type whose parameters are all `never`, of which it has some?
    fn takes_only_never(&self, f: TyId) -> bool {
        match self.kind(f) {
            TyKind::FnPtr { params, .. } => {
                !params.is_empty()
                    && (params.iter()).all(|&p| matches!(self.kind(p), TyKind::Never))
            }
            _ => false,
        }
    }
}

impl FnLower<'_, '_> {
    /// In `AnyTo` the callable object type `ty` whose call can't be made: the `any` at `p`
    /// (owned) that holds another callable object of its fields, as that object, into `out`, and
    /// on to `done`. Anything else goes on in the current block, with the `any` untouched.
    pub(in crate::lower) fn any_to_never_call(
        &mut self,
        p: &Place,
        ty: TyId,
        out: &Place,
        done: vir::BlockId,
    ) {
        if !self.cx.never_call(ty) {
            return;
        }
        // Counted boxes: the box is the object (expr.rs `callable_copy`).
        self.cx.note_share(ty);
        self.cx.note_identity(ty);
        let f = self.cx.late_glue(Glue::AnyNeverCall, ty);
        let vt = self.cx.ty(ty);
        let slot = Place::local(self.temp(vt));
        let args = vec![
            Operand::Copy(proj(p, Proj::Field(0))),
            Operand::Copy(proj(p, Proj::Field(1))),
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(slot.clone())),
        ];
        let ok = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(ok), yes, no);
        self.switch_to(yes);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(slot)));
        self.goto(done);
        self.switch_to(no);
    }

    /// [`Self::any_to_never_call`] for the members of the union `ty` (`n` variants).
    pub(in crate::lower) fn union_never_call(
        &mut self,
        p: &Place,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        for v in 0..n {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            if !self.cx.never_call(pt) {
                continue;
            }
            let vt = self.cx.ty(pt);
            let val = Place::local(self.temp(vt));
            let (made, other) = (self.new_block(), self.new_block());
            self.any_to_never_call(p, pt, &val, made);
            self.goto(other);
            self.switch_to(made);
            let vp = proj(out, Proj::Cast(self.cx.view(ty, v)));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(cint(v as i128, Ty::U32)),
            );
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(Operand::Copy(val)));
            self.goto(done);
            self.switch_to(other);
        }
    }

    /// `Glue::AnyNeverCall` of `ty`: where the `any` of data `data` and descriptor `desc` holds
    /// a callable object of `ty`'s fields, that object written to `out` and `true`, the `any`
    /// taken; else `false`, the `any` kept.
    pub(in crate::lower) fn any_never_call_body(
        &mut self,
        data: vir::Local,
        desc: vir::Local,
        out: vir::Local,
        ty: TyId,
    ) {
        let dest = self.deref_param(out, ty);
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        for s in self.cx.types_held_as_any() {
            if s == ty || !(self.callable_retyped(s, ty) || self.same_def(s, ty)) {
                continue;
            }
            // Both boxes by the last pass of lowering, as noted here and above.
            self.cx.note_share(s);
            self.cx.note_identity(s);
            if !(self.cx.boxed(s) && self.cx.boxed(ty)) {
                continue;
            }
            let own = self.vtable_addr(VtableKey::Impl(imp, s));
            let desc = Operand::Copy(Place::local(desc));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, own));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let data = Operand::Copy(Place::local(data));
            self.assign(dest.clone(), Rvalue::Use(data));
            self.answer(true);
            self.switch_to(no);
        }
        self.answer(false);
    }

    /// Are `a` and `b` one generic type at different arguments?
    fn same_def(&self, a: TyId, b: TyId) -> bool {
        matches!((self.cx.kind(a), self.cx.kind(b)),
            (TyKind::Adt(a, _), TyKind::Adt(b, _)) if a == b)
    }

    fn answer(&mut self, b: bool) {
        let b = Operand::Const(Const::Bool(b), Ty::Bool);
        self.terminate(Terminator::Return(b));
    }
}
