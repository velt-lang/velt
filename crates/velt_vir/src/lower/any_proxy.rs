//! The descriptor slots of a proxy (issue #823; hir_encodings.md "Proxy and Reflect"). A
//! proxy is an `any` holding the prelude's `Proxy` object (std/lang/proxy/index.velt); the
//! member slots of its table (any_member.rs, any_set.rs) call that class's methods, which run
//! the handler's traps or forward to the target:
//!
//! | slot | calls |
//! |---|---|
//! | `AnyGet` / `AnyIndex` | `[PROXY_GET](key, receiver)` (a number key as its string) |
//! | `AnyCall` | `[PROXY_GET](key, receiver)`, then the function value it returns (`AnyApply` slot); an array method (`ArrayMethod`) is `[PROXY_ARRAY_CALL](method, args, receiver)`; `call` / `apply` / `bind` read as `undefined` on a proxy of a function are its own (proxy_apply.rs) |
//! | `AnySet` / `AnySetIndex` | `[PROXY_SET](key, value, receiver)`; `false` is Node's `TypeError` |
//! | `AnyApply` | a proxy of a function: its `apply` trap, or the call of the target (proxy_apply.rs); else not a function |
//!
//! The receiver is the proxy itself: the `Proxy` object again, with its own table.

use velt_sema::hir::{self, DynMemberKind, TyId, TyKind};

use super::any_member::{SLOT_APPLY, SLOT_CALL, SLOT_GET, ST_OK, ST_THREW, ST_UNSUPPORTED};
use super::glue::VtableKey;
use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Terminator, Ty, STR_AGG};

/// The qualified name of the prelude's `Proxy` class: a program's own classes are named after
/// their modules, which are never under `std/`.
pub(super) const PRELUDE_PROXY: &str = velt_common::std_item!(lang_proxy, "Proxy");
/// The start of the names of `Reflect`'s methods.
pub(super) const PRELUDE_REFLECT_METHODS: &str =
    velt_common::std_item!(lang_proxy_reflect, "Reflect.");
/// The prelude's array method read through a proxy (std/lang/proxy/array.velt).
pub(super) const PRELUDE_ARRAY_METHOD: &str = velt_common::std_hook!(array_method);

/// How the key reaches a proxy slot.
#[derive(Clone, Copy)]
pub(super) enum ProxyKey {
    /// The slot's parameter: the address of a string.
    Str(vir::Local),
    /// The slot's parameter: an `f64`.
    Num(vir::Local),
    /// A local holding a `symbol` (a generic key access, key_any.rs).
    Sym(vir::Local),
}

impl FnLower<'_, '_> {
    /// Is `ty` the prelude's `Proxy` class (not a program's own class of that name)?
    pub(super) fn is_proxy(&self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.name == PRELUDE_PROXY)
    }

    /// The key as an owned `any` temporary.
    pub(super) fn proxy_key(&mut self, key: ProxyKey) -> Place {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = Place::local(self.temp(avt));
        let s = self.cx.intern(TyKind::Str);
        match key {
            ProxyKey::Str(k) => {
                let kp = self.deref_param(k, s);
                let v = self.share_value(Operand::Copy(kp), s);
                self.any_box_into(v, s, &out);
            }
            ProxyKey::Num(i) => {
                let ks = self.temp(Ty::Agg(STR_AGG));
                let iv = Operand::Copy(Place::local(i));
                self.float_text_into(iv, Place::local(ks));
                self.any_box_into(Operand::Copy(Place::local(ks)), s, &out);
            }
            ProxyKey::Sym(k) => {
                let sym = self.cx.intern(TyKind::Symbol);
                self.any_box_into(Operand::Copy(Place::local(k)), sym, &out);
            }
        }
        out
    }

    /// The proxy itself (`data`, of type `ty`) as an owned `any`: the receiver its traps see.
    pub(super) fn proxy_receiver(&mut self, data: vir::Local, ty: TyId) -> Place {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = Place::local(self.temp(avt));
        let vp = self.any_value_place(data, ty);
        let v = self.share_value(Operand::Copy(vp), ty);
        self.any_box_into(v, ty, &out);
        out
    }

    /// Call the `Proxy` method `name` with `this` = `data` and the owned `args`; its result
    /// boxed into `out`. `false` when the method cannot be called from glue.
    pub(super) fn proxy_invoke(
        &mut self,
        name: &str,
        data: vir::Local,
        ty: TyId,
        args: Vec<(Place, TyId)>,
        out: &Place,
    ) -> bool {
        let Some((d, _)) = self.plain_adt(ty) else {
            return false;
        };
        let m = self
            .dyn_members_of(d)
            .into_iter()
            .find(|m| m.name == name && m.kind == DynMemberKind::Method);
        let Some(r) = m.and_then(|m| self.ready(ty, &m)) else {
            for (p, t) in args {
                self.drop_glue(p, t);
            }
            return false;
        };
        let this = self.any_this(data, ty);
        self.any_invoke(&r, this, args, out);
        true
    }

    /// [`proxy_invoke`](Self::proxy_invoke) in glue that returns `threw` for what the method
    /// throws, boxed into `out`.
    pub(super) fn proxy_invoke_catching(
        &mut self,
        name: &str,
        (data, ty): (vir::Local, TyId),
        args: Vec<(Place, TyId)>,
        out: &Place,
        threw: Operand,
    ) -> bool {
        let m = self.plain_adt(ty).and_then(|(d, _)| {
            (self.dyn_members_of(d).into_iter())
                .find(|m| m.name == name && m.kind == DynMemberKind::Method)
        });
        let Some((r, e)) = (m.and_then(|m| self.ready(ty, &m))).and_then(|r| {
            let e = r.throws?;
            Some((r, e))
        }) else {
            return self.proxy_invoke(name, data, ty, args, out);
        };
        let this = self.any_this(data, ty);
        let v = self.call_catching_as(e, out, threw, vec![], |s| s.invoke_ready(&r, this, args));
        self.any_box_result(v, &r, out);
        true
    }

    /// [`proxy_invoke`](Self::proxy_invoke) in a call slot (or `AnyApplyThis`'s glue): in a
    /// program whose calls through `any` throw, an error the method throws leaves the slot with
    /// `ST_THREW` (any_threw.rs `call_catching`). The owned `after` are dropped after the call, on
    /// both ways out.
    pub(super) fn slot_invoke(
        &mut self,
        name: &str,
        (data, ty): (vir::Local, TyId),
        args: Vec<(Place, TyId)>,
        out: &Place,
        after: Vec<(Place, TyId)>,
    ) -> i128 {
        let m = self.plain_adt(ty).and_then(|(d, _)| {
            (self.dyn_members_of(d).into_iter())
                .find(|m| m.name == name && m.kind == DynMemberKind::Method)
        });
        let Some(r) = m.and_then(|m| self.ready_with(ty, &m, true)) else {
            for (p, t) in args.into_iter().chain(after) {
                self.drop_glue(p, t);
            }
            return ST_UNSUPPORTED;
        };
        let this = self.any_this(data, ty);
        match self.slot_catches(r.throws) {
            Some(e) => {
                let v = self.call_catching(e, out, after, |s| s.invoke_ready(&r, this, args));
                self.any_box_result(v, &r, out);
            }
            None => {
                self.any_invoke(&r, this, args, out);
                for (p, t) in after {
                    self.drop_glue(p, t);
                }
            }
        }
        ST_OK
    }

    /// The method `name` of the `Proxy` class without arguments on the proxy `data`: its result,
    /// owned and not boxed (`None`: the program has no such method).
    pub(super) fn proxy_invoke_typed(
        &mut self,
        name: &str,
        data: vir::Local,
        ty: TyId,
    ) -> Option<Operand> {
        let (d, _) = self.plain_adt(ty)?;
        let m = self
            .dyn_members_of(d)
            .into_iter()
            .find(|m| m.name == name && m.kind == DynMemberKind::Method)?;
        let r = self.ready(ty, &m)?;
        let this = self.any_this(data, ty);
        Some(self.invoke_ready(&r, this, vec![]))
    }

    /// `AnyGet` / `AnyIndex` of a proxy: `[PROXY_GET](key, receiver)` into `*out`.
    pub(super) fn proxy_get_body(
        &mut self,
        data: vir::Local,
        key: ProxyKey,
        out: &Place,
        ty: TyId,
    ) {
        let any = self.cx.any_ty();
        let k = self.proxy_key(key);
        let r = self.proxy_receiver(data, ty);
        let st = match self.proxy_invoke(
            velt_common::std_key!(proxy_get),
            data,
            ty,
            vec![(k, any), (r, any)],
            out,
        ) {
            true => ST_OK,
            false => ST_UNSUPPORTED,
        };
        self.ret_status(st);
    }

    /// `AnyCall` of a proxy: `p.m(args)` reads `m` through the `get` trap, then calls the value
    /// it returns (through that value's own apply slot, which owns the arguments).
    pub(super) fn proxy_call_body(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        self.proxy_own_call((data, key, argv, argc, out), ty);
        // A handler without traps: the call on the target itself.
        let plain = Place::local(self.temp(avt));
        if !self.proxy_invoke(velt_common::std_key!(proxy_plain), data, ty, vec![], &plain) {
            self.any_drop_args_all(argv, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let b = self.cx.intern(TyKind::Bool);
        let is_plain = self.any_unbox(&plain, any, b);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_plain, yes, no);
        self.switch_to(yes);
        self.proxy_fn_keys((data, key, argv, argc, out), ty, None);
        let t = Place::local(self.temp(avt));
        if !self.proxy_invoke(velt_common::std_key!(proxy_target), data, ty, vec![], &t) {
            self.any_drop_args_all(argv, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let (td, tdesc) = self.any_parts(Operand::Copy(t.clone()), any);
        self.proxy_plain_fn((&t, &td, &tdesc), (data, key, argv, argc, out), ty);
        let a = [key, argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let mut args = vec![td.clone()];
        args.extend(a);
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(tdesc.clone(), SLOT_CALL, args, p);
        self.proxy_value_of((data, key, out), ty, [&td, &tdesc], &st);
        self.drop_glue(t, any);
        self.terminate(Terminator::Return(st));
        self.switch_to(no);
        let f = Place::local(self.temp(avt));
        let k = self.proxy_key(ProxyKey::Str(key));
        let r = self.proxy_receiver(data, ty);
        if !self.proxy_invoke(
            velt_common::std_key!(proxy_get),
            data,
            ty,
            vec![(k, any), (r, any)],
            &f,
        ) {
            self.any_drop_args_all(argv, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let (fd, fdesc) = self.any_parts(Operand::Copy(f.clone()), any);
        // `p.call(...)` & co. of a proxy of a function, read through the `get` trap (proxy_apply.rs).
        self.proxy_fn_keys((data, key, argv, argc, out), ty, Some((&f, &fdesc)));
        self.proxy_fn_call((&f, fd, fdesc), (data, argv, argc, out), ty);
    }

    /// In the call of a member through a proxy without traps, whose target is the owned `any` `t` (parts
    /// `td`, `tdesc`): where the program has functions that take `this`, the member is read, and a
    /// function called with the proxy as its `this`. Goes on for a member that isn't read as a function.
    fn proxy_plain_fn(
        &mut self,
        (t, td, tdesc): (&Place, &Operand, &Operand),
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        if !self.has_this_fns() {
            return;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let f = Place::local(self.temp(avt));
        self.any_nothing_into(hir::Nothing::Undefined, &f);
        let fa = self.addr(f.clone());
        let args = vec![td.clone(), Operand::Copy(Place::local(key)), fa];
        let st = self.any_slot(tdesc.clone(), SLOT_GET, args, vec![Ty::Ptr; 3]);
        let st = self.any_get_status(st);
        // (An error of a getter is in `f`.)
        let is = |lw: &mut Self, status: i128| {
            let of = Rvalue::Binary(BinOp::Eq, st.clone(), super::cint(status, Ty::U8));
            let is = lw.rvalue_temp(Ty::Bool, of);
            let (yes, no) = (lw.new_block(), lw.new_block());
            lw.branch(is, yes, no);
            lw.switch_to(yes);
            no
        };
        let on = is(self, ST_THREW);
        let to = self.operand_place(Operand::Copy(Place::local(out)), Ty::Ptr);
        let to = proj(&to, vir::Proj::Deref(avt));
        self.assign(to, Rvalue::Use(Operand::Copy(f.clone())));
        self.any_drop_args_all(argv, argc);
        self.drop_glue(t.clone(), any);
        self.ret_status(ST_THREW);
        self.switch_to(on);
        let (fd, fdesc) = self.any_parts(Operand::Copy(f.clone()), any);
        let tag = self.any_tag_of(fdesc.clone());
        let want = super::cint(super::any::TAG_FUNCTION as i128, Ty::U64);
        let is_fn = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_fn, yes, no);
        self.switch_to(yes);
        // A class's method is called on the target.
        let method = self.is_unbound(fd.clone(), fdesc.clone());
        let yes = self.new_block();
        self.branch(method, no, yes);
        self.switch_to(yes);
        self.drop_glue(t.clone(), any);
        self.proxy_fn_call((&f, fd, fdesc), (data, argv, argc, out), ty);
        self.switch_to(no);
        self.drop_glue(f, any);
    }

    /// The call of the owned member `f` a proxy gave, with the proxy as its `this`, and the slot's return.
    fn proxy_fn_call(
        &mut self,
        (f, fd, fdesc): (&Place, Operand, Operand),
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let any = self.cx.any_ty();
        self.this_fn_method_call((f, any, &fd, &fdesc), (data, argv, argc, out), ty);
        self.proxy_array_call(f, fdesc.clone(), (data, argv, argc, out), ty);
        let a = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let args = [vec![fd], a.to_vec()].concat();
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(fdesc, SLOT_APPLY, args, p);
        self.drop_glue(f.clone(), any);
        self.terminate(Terminator::Return(st));
    }

    /// The type of velt/lang/proxy's `ArrayMethod`, when the program makes one (its constructor
    /// notes it): asking for its table elsewhere would compile the array methods it runs.
    pub(super) fn array_method_ty(&mut self) -> Option<TyId> {
        if !self.cx.std_used("arrayMethod") {
            return None;
        }
        let d = self.cx.class_named(PRELUDE_ARRAY_METHOD)?;
        Some(self.cx.intern(TyKind::Adt(d, vec![])))
    }

    /// In `proxy_call_body`, after the `get` trap answered `f` (descriptor `fdesc`): when `f` is
    /// an array method (`ArrayMethod`), the arguments as an `any[]` and
    /// `[PROXY_ARRAY_CALL](f, args, receiver)`, which runs the method on the proxy. Continues in the
    /// block for any other `f`.
    fn proxy_array_call(
        &mut self,
        f: &Place,
        fdesc: Operand,
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let Some(m) = self.array_method_ty() else {
            return;
        };
        let any = self.cx.any_ty();
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let mdesc = self.vtable_addr(VtableKey::Impl(imp, m));
        let is_m = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, fdesc, mdesc));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_m, yes, no);
        self.switch_to(yes);
        // The arguments move into the array.
        let (arr, arr_ty) = self.argv_array(argv, argc);
        let r = self.proxy_receiver(data, ty);
        let outp = self.any_out(out);
        let args = vec![(f.clone(), any), (arr, arr_ty), (r, any)];
        let key = velt_common::std_key!(proxy_array_call);
        let st = self.slot_invoke(key, (data, ty), args, &outp, vec![]);
        self.ret_status(st);
        self.switch_to(no);
    }

    /// `AnySet` / `AnySetIndex` of a proxy: `[PROXY_SET](key, *v, receiver)`; a trap returning
    /// `false` throws Node's `TypeError` (module code is strict).
    pub(super) fn proxy_set_body(
        &mut self,
        data: vir::Local,
        key: ProxyKey,
        v: vir::Local,
        ty: TyId,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let k = self.proxy_key(key);
        // The key again for the message (the call takes `k`).
        let shown = self.proxy_key(key);
        let vp = self.any_out(v);
        let val = Place::local(self.copy_to_temp(Operand::Copy(vp), avt));
        let r = self.proxy_receiver(data, ty);
        let res = Place::local(self.temp(avt));
        let args = vec![(k, any), (val, any), (r, any)];
        if !self.proxy_invoke(velt_common::std_key!(proxy_set), data, ty, args, &res) {
            self.drop_glue(shown, any);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let b = self.cx.intern(TyKind::Bool);
        let ok = self.any_unbox(&res, any, b);
        let (good, bad) = (self.new_block(), self.new_block());
        self.branch(ok, good, bad);
        self.switch_to(bad);
        // The key is a boxed string (`proxy_key`): its data is the string's address.
        let ka = Operand::Copy(proj(&shown, vir::Proj::Field(0)));
        self.proxy_set_refused(data, ty, &ka);
        self.switch_to(good);
        self.drop_glue(shown, any);
        self.ret_status(ST_OK);
    }

    /// Drop every argument of `argv`.
    fn any_drop_args_all(&mut self, argv: vir::Local, argc: vir::Local) {
        self.any_drop_args(argv, 0, argc);
    }
}

impl super::Cx<'_> {
    /// Is `t` velt/lang/proxy's `ArrayMethod` (an array method read through `Reflect.get`), which
    /// `typeof` and `console.log` show as the function it stands for?
    pub(super) fn is_array_method(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        matches!(self.hir.def(*d), hir::Def::Adt(a) if a.name == PRELUDE_ARRAY_METHOD)
    }

    /// Is a value of object type `t` a function in JavaScript: an array method read as a value
    /// (`Reflect.get(a, "map")`), a function with properties (its first field is the hidden
    /// `#call`) or a class (`#new`; hir_encodings.md "Functions with properties", "Classes as
    /// values")?
    pub(super) fn is_function_object(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return false;
        };
        // A callable object's function (`#call`, `#new`), or an overloaded function's value
        // (its first signature `#0`, velt_sema typeof_generic.rs).
        let hidden = |a: &hir::AdtDef| {
            (a.fields.first()).is_some_and(|f| matches!(f.name.as_str(), "#call" | "#new" | "#0"))
        };
        self.is_array_method(t)
            || self.is_this_fn(t)
            || matches!(self.hir.def(*d), hir::Def::Adt(a) if hidden(a))
    }
}
