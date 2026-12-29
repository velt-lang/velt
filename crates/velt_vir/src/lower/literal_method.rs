//! An object literal's method that uses `this` read as a value through `any` (#4678). Sema stores
//! such a method as a function in the literal's field that takes the object first
//! (velt_sema `literal_this.rs`); a call through `any` passes it (`any_call_body`'s slot method).
//! Read as a value (`o.m`, `Reflect.get(o, "m", r)`, a proxy's `get` trap forwarding to it), the
//! function alone would take its first argument as the object. `AnyGet` gives instead
//! std/lang/this_fn/literal_method.velt's `literalMethod(m, name, length, anyThis)`, a `ThisFn`: a
//! call through a proxy or an `any` passes the object it reads the function from (a proxy itself
//! where the literal has the method for any `this`, velt_sema `literal_receiver.rs`, else its target),
//! and `call`, `apply` and `bind` take it as an argument, as JavaScript's method value; two reads
//! of one method are the same value (`ThisFn` `[THIS_FN_SAME]`, `any_same_body`). A program that
//! can't read such a method as a value doesn't load the hook (velt_sema lazy_std
//! `literal_method.rs`), and reads the function as before.

use velt_sema::hir::{self, DefId, DynMemberKind, ExprKind, FloatTy, StmtKind, TyId, TyKind};

use super::any::TAG_FUNCTION;
use super::any_member::ST_OK;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

/// The hook (velt_common `std_hooks.rs`).
const LITERAL_METHOD: &str = velt_common::std_hook!(literal_method);

impl FnLower<'_, '_> {
    /// The fields of `d` (named `fields`) that hold an object literal's method using `this`: a
    /// method of the same name passes the object (#3773).
    pub(super) fn this_methods(&self, d: DefId, fields: &[String]) -> Vec<String> {
        (self.dyn_members_of(d).into_iter())
            .filter(|m| m.kind == DynMemberKind::Method && fields.contains(&m.name))
            .map(|m| m.name)
            .collect()
    }

    /// In the `AnySet` slot of the object type `ty` (its value at `vp`), for its field `i` that holds a
    /// method taking the object first: a function in the `any` at `*v` made such a method and stored
    /// (velt_sema `dynamic_fn_views/method.rs`), and the slot's return; else on to what stores any other value.
    pub(super) fn method_replaced(&mut self, v: vir::Local, (vp, ty): (&Place, TyId), i: u32) {
        let fty = self.cx.member_ty(ty, i);
        let Some(view) = self.cx.method_view(fty) else {
            return;
        };
        let held = self.any_out(v);
        let desc = Operand::Copy(proj(&held, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let want = cint(TAG_FUNCTION as i128, Ty::U64);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let arg = self.addr(held);
        let made = self.call_std_hook(view, vec![], vec![arg]);
        let at = self.field_place(vp, ty, i);
        self.any_replace(at, made, fty);
        self.ret_status(ST_OK);
        self.switch_to(no);
    }

    /// In a slot of the object type `ty` (its value at `vp`), for its field `i` that holds a method
    /// taking the object first: where a write through `any` made it ([`Self::method_replaced`]), `then`
    /// with the `any` written, as JavaScript has it there, which ends the block; else on.
    pub(super) fn when_replaced(
        &mut self,
        (vp, ty): (&Place, TyId),
        i: u32,
        then: impl FnOnce(&mut Self, Place),
    ) {
        let fty = self.cx.member_ty(ty, i);
        let Some(view) = self.cx.method_view(fty) else {
            return;
        };
        // The closure it returns, or none in one never called.
        if let Some(def) = made_closure(&self.cx.fn_def(view).body.block) {
            let at = self.field_place(vp, ty, i);
            self.written_method(&at, def, then);
        }
    }

    /// The field with the function that takes any object as the `this` of the method in field `i` of
    /// the object type `ty`, where sema stored one (`literal_receiver.rs`).
    fn open_method(&self, ty: TyId, i: u32) -> Option<u32> {
        let (d, _) = self.plain_adt(ty)?;
        let fields = &self.cx.adt_def(d).fields;
        let open = format!("#call {}", fields[i as usize].name);
        fields.iter().position(|f| f.name == open).map(|j| j as u32)
    }

    /// In the `AnyGet` slot of the object type `ty` (its value at `data`), for its field `i` of
    /// the function type `fty` holding a method that takes the object first: the method as a
    /// value into `out` (module docs), or the function a write put there. `false` when the program
    /// doesn't have the hook.
    pub(super) fn literal_method_into(
        &mut self,
        (data, ty): (vir::Local, TyId),
        (i, fty): (u32, TyId),
        out: &Place,
    ) -> bool {
        let any = self.cx.any_ty();
        let vp = self.any_value_place(data, ty);
        self.when_replaced((&vp, ty), i, |lw, written| {
            let v = lw.share_value(Operand::Copy(written), any);
            lw.assign(out.clone(), Rvalue::Use(v));
            lw.ret_status(ST_OK);
        });
        if self.cx.std_hook_if_loaded(LITERAL_METHOD).is_none() {
            return false;
        }
        let avt = self.cx.ty(any);
        let open = self.open_method(ty, i);
        let fp = self.field_place(&vp, ty, i);
        // Its `length` and `name`, as the function itself gives them (fn_shapes.rs).
        let code = Operand::Copy(proj(&fp, Proj::Field(0)));
        let n = self.fn_length_of(code.clone());
        let len = Place::local(self.temp(avt));
        let f64_ = self.cx.intern(TyKind::Float(FloatTy::F64));
        self.any_box_into(n, f64_, &len);
        let s = self.fn_name_of(code);
        let name = Place::local(self.temp(avt));
        let st = self.cx.str_ty();
        self.any_box_into(s, st, &name);
        let (fp, fty) = match open {
            Some(j) => (self.field_place(&vp, ty, j), self.cx.member_ty(ty, j)),
            None => (fp, fty),
        };
        let f = self.share_value(Operand::Copy(fp), fty);
        let m = Place::local(self.temp(avt));
        self.any_box_into(f, fty, &m);
        let (ma, na, la) = (self.addr(m), self.addr(name), self.addr(len));
        let (ma, na, la) = (ty::Any::moved(ma), ty::Any::moved(na), ty::Any::moved(la));
        let any_this = Operand::Const(vir::Const::Bool(open.is_some()), Ty::Bool);
        let any_this = ty::Bool::arg(any_this);
        let r = hooks::literal_method(self, ma, na, la, any_this).emit_std(self);
        self.assign(out.clone(), Rvalue::Use(r));
        true
    }

    /// `AnySame` of two `ThisFn` objects `a` and `b` (of type `ty`): `ThisFn[THIS_FN_SAME]`, so
    /// two reads of one literal's method are the same value. `None` for another type.
    pub(super) fn this_fn_same(
        &mut self,
        a: vir::Local,
        b: vir::Local,
        ty: TyId,
    ) -> Option<Operand> {
        let args = vec![
            Operand::Copy(Place::local(a)),
            Operand::Copy(Place::local(b)),
        ];
        self.this_fn_method(ty, velt_common::std_key!(this_fn_same), args, Ty::Bool)
    }

    /// `AnyHash` of the `ThisFn` object `data` (of type `ty`): `ThisFn[THIS_FN_HASH]`, agreeing
    /// with [`Self::this_fn_same`]. `None` for another type.
    pub(super) fn this_fn_hash(&mut self, data: vir::Local, ty: TyId) -> Option<Operand> {
        let args = vec![Operand::Copy(Place::local(data))];
        self.this_fn_method(ty, velt_common::std_key!(this_fn_hash), args, Ty::U64)
    }

    /// The call of `ThisFn`'s method `key` with `args` (the object first), its result of `rt`.
    fn this_fn_method(
        &mut self,
        ty: TyId,
        key: &str,
        args: Vec<Operand>,
        rt: Ty,
    ) -> Option<Operand> {
        if !self.cx.is_this_fn(ty) {
            return None;
        }
        let (d, _) = self.plain_adt(ty)?;
        let m = self.class_method(d, key);
        let out = Place::local(self.temp(rt));
        self.call_plain(m, vec![], args, Some(out.clone()));
        Some(Operand::Copy(out))
    }
}

/// The closure a conversion to a method returns (velt_sema `dynamic_fn_views.rs`).
fn made_closure(b: &hir::Block) -> Option<DefId> {
    fn of(e: &hir::Expr) -> Option<DefId> {
        match &e.kind {
            ExprKind::Closure(d) => Some(*d),
            ExprKind::Block(b) => made_closure(b),
            ExprKind::Call { args, .. } => match args.as_slice() {
                [x] => of(x),
                _ => None,
            },
            _ => None,
        }
    }
    if let Some(v) = &b.value {
        return of(v);
    }
    match &b.stmts.last()?.kind {
        StmtKind::Return(Some(v)) => of(v),
        _ => None,
    }
}
