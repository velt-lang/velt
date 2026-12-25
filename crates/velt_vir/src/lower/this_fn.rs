//! Calls of a function whose `this` is bound at the call: std/lang/this_fn/index.velt's `ThisFn`, the
//! value of a function expression with a `this: any` parameter (sema `this_fn_expr.rs`). Held
//! as an `any` (a `Function`), it is a function: `typeof` is `"function"` (`Cx::is_function_object`),
//! a plain call `f(x)` (its `AnyApply` slot, any_glue.rs) is `[THIS_FN_APPLY](undefined, [x])`, and a method call
//! through a proxy or an `any` object (`proxy_call_body`, `any_call_body`) is
//! `[THIS_FN_APPLY](receiver, args)` with that object as `this`.
//! Its `call`, `apply` and `bind` are methods of the class. A program without such a function
//! expression doesn't load the class, and its code is unchanged.

use velt_sema::hir::{self, TyId, TyKind};

use super::any_awaited::Awaits;
use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

/// The qualified name of std/lang/this_fn/index.velt's class.
pub(super) const STD_THIS_FN: &str = velt_common::std_hook!(this_fn);

impl super::Cx<'_> {
    /// Is `t` std/lang/this_fn/index.velt's `ThisFn` (module docs)?
    pub(super) fn is_this_fn(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        matches!(self.hir.def(*d), hir::Def::Adt(a) if a.name == STD_THIS_FN)
    }
}

impl FnLower<'_, '_> {
    /// The type of `ThisFn`, when the program has it.
    fn this_fn_ty(&mut self) -> Option<TyId> {
        let d =
            self.cx.hir.all_defs().iter().position(
                |d| matches!(d, hir::Def::Adt(a) if !a.absent && a.name == STD_THIS_FN),
            )?;
        Some(self.cx.intern(TyKind::Adt(hir::DefId(d as u32), vec![])))
    }

    /// The `argc` arguments at `argv` (owned `any`s, one after the other) moved into an owned
    /// `any[]`, with its type.
    pub(super) fn argv_array(&mut self, argv: vir::Local, argc: vir::Local) -> (Place, TyId) {
        let any = self.cx.any_ty();
        let n = Operand::Copy(Place::local(argc));
        let arr = Place::local(self.inline_array_with_len(n.clone(), any));
        let (size, _) = self.stride(any);
        let bytes = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, n, cint(size as i128, Ty::U64)),
        );
        let first = self.elem_place(&arr, cint(0, Ty::U64), any);
        let dst = self.addr(first);
        self.mem_copy_dyn(dst, Operand::Copy(Place::local(argv)), bytes, false);
        let arr_ty = self.cx.intern(TyKind::Array(any));
        let arr = if self.cx.boxed(arr_ty) {
            let v = self.box_value(Operand::Copy(arr), arr_ty);
            Place::local(self.copy_to_temp(v, Ty::Ptr))
        } else {
            arr
        };
        (arr, arr_ty)
    }

    /// `[THIS_FN_APPLY](this, args)` on the `ThisFn` at `data` (of type `ty`) with the owned `this`
    /// and the arguments at `argv`, its result into `*out`, the owned `after` dropped after it;
    /// returns the status.
    fn this_fn_invoke(
        &mut self,
        data: vir::Local,
        ty: TyId,
        this: Place,
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
        after: Vec<(Place, TyId)>,
    ) -> i128 {
        let any = self.cx.any_ty();
        let (arr, arr_ty) = self.argv_array(argv, argc);
        let outp = self.any_out(out);
        let args = vec![(this, any), (arr, arr_ty)];
        let key = velt_common::std_key!(this_fn_apply);
        self.slot_invoke(key, (data, ty), args, &outp, after)
    }

    /// In the `AnyCall` slot of a type `ty`, when it is `ThisFn` (or velt/lang/proxy's `ArrayMethod`,
    /// which has the same two methods): `f.call(thisArg, ...args)` is
    /// `[THIS_FN_APPLY](thisArg, args)` and `f.bind(thisArg, ...args)` is `[THIS_FN_BIND](thisArg, args)` (a
    /// method's rest parameter is not packed through `any`). Continues in the block for the
    /// other keys.
    pub(super) fn this_fn_call_keys(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        // An array method read from `Array.prototype` (any_array_proto.rs) has them too.
        if !self.cx.is_this_fn(ty) && !self.cx.is_array_method(ty) {
            return;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let arr_ty = self.cx.intern(TyKind::Array(any));
        for (name, method) in [
            ("call", velt_common::std_key!(this_fn_apply)),
            ("bind", velt_common::std_key!(this_fn_bind)),
        ] {
            let next = self.on_key(key, name);
            // `thisArg`: the first argument (moved out), else `undefined`.
            let this = Place::local(self.temp(avt));
            let some = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(
                    BinOp::Gt,
                    Operand::Copy(Place::local(argc)),
                    cint(0, Ty::U64),
                ),
            );
            let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(some, yes, no);
            self.switch_to(yes);
            let first = self.any_arg_place(argv, cint(0, Ty::U64));
            self.assign(this.clone(), Rvalue::Use(Operand::Copy(first)));
            self.goto(join);
            self.switch_to(no);
            let imp = self.cx.hir.any_impl().unwrap_or(0);
            let u = self.dynamic_undefined_moved(imp, any);
            self.assign(this.clone(), Rvalue::Use(u));
            self.goto(join);
            self.switch_to(join);
            let (arr, _) = self.any_rest_arg(argv, argc, 1, arr_ty);
            let outp = self.any_out(out);
            let args = vec![(this, any), (arr, arr_ty)];
            let st = self.slot_invoke(method, (data, ty), args, &outp, vec![]);
            self.ret_status(st);
            self.switch_to(next);
        }
    }

    /// The `AnyApply` slot of `ThisFn` (`ty`): a plain call, with `undefined` as `this`.
    pub(super) fn this_fn_apply_body(
        &mut self,
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let u = self.dynamic_undefined_moved(imp, any);
        let this = Place::local(self.copy_to_temp(u, avt));
        let st = self.this_fn_invoke(data, ty, this, (argv, argc, out), vec![]);
        self.ret_status(st);
    }

    /// In an `AnyCall` slot: ends the block with the call of `held` (owned, of the dynamic type
    /// `fty`), a member read of the object `data` of type `ty`, with the object as `this`, and
    /// returns its status. One function does it for all types where the program has functions that
    /// take a `this` (`ThisFn`) or proxies.
    pub(super) fn call_held(
        &mut self,
        (held, fty): (Place, TyId),
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        // The object as the `any` this slot was reached through.
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let desc = self.vtable_addr(VtableKey::Impl(imp, ty));
        self.call_held_on((held, fty), (data, desc), (argv, argc, out));
    }

    /// [`Self::call_held`] of a member of the object whose `any` is `data` and `desc`.
    pub(super) fn call_held_on(
        &mut self,
        (held, fty): (Place, TyId),
        (data, desc): (vir::Local, Operand),
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
    ) {
        let [v, c, o] = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let st = if self.this_fn_ty().is_none() && self.cx.prelude_proxy_ty().is_none() {
            let (fd, fdesc) = self.any_parts(Operand::Copy(held.clone()), fty);
            let st = self.any_call_slot((fd, fdesc, None), (v, c, o), Awaits::AsCalled);
            let st = self.rvalue_temp(Ty::U8, Rvalue::Use(st));
            self.drop_glue(held, fty);
            st
        } else {
            let avt = self.cx.ty(fty);
            let this = Place::local(self.temp(avt));
            let object = Operand::Copy(Place::local(data));
            self.assign(proj(&this, Proj::Field(0)), Rvalue::Use(object));
            self.assign(proj(&this, Proj::Field(1)), Rvalue::Use(desc));
            let c = self.told_awaited(c);
            let args = vec![self.addr(held), self.addr(this), v, c, o];
            self.call_glue(super::glue::Glue::AnyCallHeld, fty, args)
        };
        self.terminate(vir::Terminator::Return(st));
    }

    /// The body of `Glue::AnyCallHeld` for the dynamic type `fty`.
    pub(super) fn call_held_body(&mut self, args: &[vir::Local], fty: TyId) {
        let &[held, this, argv, argc, out] = args else {
            super::ice(format_args!(
                "AnyCallHeld glue of {} parameters",
                args.len()
            ));
        };
        let vt = self.cx.ty(fty);
        let held = self.deref_param(held, fty);
        let f = Place::local(self.copy_to_temp(Operand::Copy(held), vt));
        let (fd, fdesc) = self.any_parts(Operand::Copy(f.clone()), fty);
        let any = self.cx.any_ty();
        let object = self.deref_param(this, any);
        let receiver = |lw: &mut Self| {
            let v = lw.share_value(Operand::Copy(object.clone()), any);
            let avt = lw.cx.ty(any);
            Place::local(lw.copy_to_temp(v, avt))
        };
        self.member_call((&f, fty, &fd, &fdesc), (argv, argc, out), &receiver);
        let [v, c, o] = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let st = self.any_call_slot((fd, fdesc, None), (v, c, o), Awaits::AsCalled);
        let st = self.rvalue_temp(Ty::U8, Rvalue::Use(st));
        self.drop_glue(f, fty);
        self.terminate(vir::Terminator::Return(st));
    }

    /// In an `AnyCall` slot, after reading the member `f` (owned, of the dynamic type `fty`;
    /// `any` parts `fd`, `fdesc`) for
    /// a call on the object `data` (of type `pty`; a proxy's `get` trap answered it): when `f`
    /// is a `ThisFn`, its call with the object as `this`. Continues in the block for any
    /// other `f`.
    pub(super) fn this_fn_method_call(
        &mut self,
        (f, fty, fd, fdesc): (&Place, TyId, &Operand, &Operand),
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        pty: TyId,
    ) {
        let receiver = |lw: &mut Self| lw.proxy_receiver(data, pty);
        self.member_call((f, fty, fd, fdesc), (argv, argc, out), &receiver);
    }

    /// [`Self::this_fn_method_call`] with what `receiver` gives, an owned `any`, as `this`.
    fn member_call(
        &mut self,
        (f, fty, fd, fdesc): (&Place, TyId, &Operand, &Operand),
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
        receiver: &dyn Fn(&mut Self) -> Place,
    ) {
        // A proxy (of a function): its call with the object as `this` too.
        self.proxy_method_call((f, fty, fd, fdesc), (argv, argc, out), receiver);
        let Some(t) = self.this_fn_ty() else {
            return;
        };
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let tdesc = self.vtable_addr(VtableKey::Impl(imp, t));
        let is_t = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, fdesc.clone(), tdesc));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_t, yes, no);
        self.switch_to(yes);
        let fl = self.copy_to_temp(fd.clone(), Ty::Ptr);
        let r = receiver(self);
        let st = self.this_fn_invoke(fl, t, r, (argv, argc, out), vec![(f.clone(), fty)]);
        self.ret_status(st);
        self.switch_to(no);
    }

    /// The `AnyApplyThis` call of the function value `data` / `desc` with `this` at `this` (a
    /// borrowed `any`): one glue function per program (`Glue::AnyApplyThis`, keyed by `ThisFn`,
    /// or by `Proxy` in a program that has it and no `ThisFn`: a proxy's apply gets the `this`,
    /// #3999), the status of the call (`None` in a program with neither, which calls as
    /// `AnyApply`).
    pub(super) fn any_apply_this_call(
        &mut self,
        (data, desc, this): (Operand, Operand, Operand),
        (argv, argc, out): (Operand, Operand, Operand),
    ) -> Option<Operand> {
        let t = self.this_fn_ty().or_else(|| self.cx.prelude_proxy_ty())?;
        self.cx.note_any_apply();
        let args = vec![data, desc, this, argv, argc, out];
        Some(self.call_glue(super::glue::Glue::AnyApplyThis, t, args))
    }

    /// The body of `Glue::AnyApplyThis` (`ty`: `ThisFn`, or `Proxy` in a program without it): a
    /// `ThisFn`, or velt/lang/proxy's `ArrayMethod` (`p["push"](x)` on a proxy of an array), gets
    /// a share of `*this` as its `this`, and a proxy's apply gets `*this` (`proxy_apply_this`);
    /// any other value is called through its own `AnyApply` slot (`ST_NOT_FN` for a value that
    /// is no function), as `AnyApply` calls it.
    pub(super) fn any_apply_this_body(&mut self, args: &[vir::Local], ty: TyId) {
        let &[data, desc, this, argv, argc, out] = args else {
            panic!("ICE: AnyApplyThis glue of {} parameters", args.len());
        };
        let d = Operand::Copy(Place::local(desc));
        let this_fn = self.this_fn_ty().filter(|&t| t == ty);
        for t in this_fn.into_iter().chain(self.array_method_ty()) {
            let imp = self.cx.hir.any_impl().unwrap_or(0);
            let tdesc = self.vtable_addr(VtableKey::Impl(imp, t));
            let is_t = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, d.clone(), tdesc));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is_t, yes, no);
            self.switch_to(yes);
            let any = self.cx.any_ty();
            let avt = self.cx.ty(any);
            let held = self.deref_param(this, any);
            let v = self.share_value(Operand::Copy(held), any);
            let r = Place::local(self.copy_to_temp(v, avt));
            let st = self.this_fn_invoke(data, t, r, (argv, argc, out), vec![]);
            self.ret_status(st);
            self.switch_to(no);
        }
        self.proxy_apply_this((data, d.clone(), this), (argv, argc, out));
        let a = [data, argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(d, super::any_member::SLOT_APPLY, a.to_vec(), p);
        self.terminate(crate::vir::Terminator::Return(st));
    }
}
