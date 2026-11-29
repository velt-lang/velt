//! Calling a proxy (#3978; hir_encodings.md "Proxy and Reflect"). A proxy of a function is a
//! function, as in JavaScript: `typeof p` is `"function"` (`[PROXY_IS_FUNCTION]`), and a call
//! runs the handler's `apply` trap with the target, `this` and the arguments as an array, or,
//! without one, calls the target with the same `this` and arguments. A proxy of anything else
//! is no function (Node's `p is not a function`).
//!
//! `[PROXY_CALLEE]` (std/lang/proxy/index.velt) walks the chain of proxies to what the call runs:
//! `null` when a proxy on it has an `apply` trap, which `[PROXY_APPLY](thisArg, args)` runs; else
//! the function at its end, called through its own slots, as a plain call (`AnyApply`) or with
//! `this` (`AnyApplyThis`, which only a `ThisFn` reads); `undefined` (the target is no function)
//! answers `ST_NOT_FN` from its slot.
//!
//! | call | `this` |
//! |---|---|
//! | `p(args)` (the proxy's `AnyApply` slot) | `undefined` |
//! | `o.p(args)`, `o[k](args)` of a proxy member (`this_fn_method_call`, `AnyApplyThis`) | `o` |
//!
//! Errors: a call from glue ends the process with an error the trap throws (`Uncaught …`, as
//! for any function called through `any`). Where a trap of the program may throw,
//! `p(args)` in a user module (`AnyApply`, whose throw source sema adds: `any_op`) tests for a
//! proxy whose call runs a trap and calls `[PROXY_APPLY]` directly, as a call of a throwing
//! function (`proxy_apply_route`, proxy_throws.rs), so the error reaches the caller's `catch`.

use velt_sema::hir::TyId;

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::any_member::{SLOT_APPLY, SLOT_CALL, ST_OK, ST_UNSUPPORTED};
use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// An `AnyCall` slot's status when its member is a proxy whose `apply` trap may throw: left
/// uncalled in `*out`, the arguments still the caller's, which calls it (`proxy_trap_member`).
const ST_PROXY_TRAP: i128 = 4;

/// The `this` of a call of a proxy.
pub(super) enum ProxyThis {
    /// A plain call: `undefined`.
    Undefined,
    /// The address of a borrowed `any` (a glue parameter).
    Borrowed(vir::Local),
    /// An owned `any`, which the call consumes.
    Owned(Place),
}

impl FnLower<'_, '_> {
    /// Whether the `any` descriptor `desc` is a proxy's (`pty`: `Proxy`).
    pub(super) fn desc_is_proxy(&mut self, desc: Operand, pty: TyId) -> Operand {
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let pdesc = self.vtable_addr(VtableKey::Impl(imp, pty));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, pdesc))
    }

    /// The call of the proxy at `data` (of type `ty`: `Proxy`) with `this` and the owned
    /// arguments at `argv`, its result into `*out`; `drop` (the value the proxy was read as, owned)
    /// is dropped after it. Ends the block, returning the call's status (module docs).
    pub(super) fn proxy_apply_call(
        &mut self,
        (data, ty): (vir::Local, TyId),
        this: ProxyThis,
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
        drop: Option<(&Place, TyId)>,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let c = Place::local(self.temp(avt));
        if !self.proxy_invoke(velt_common::std_key!(proxy_callee), data, ty, vec![], &c) {
            if let ProxyThis::Owned(t) = this {
                self.drop_glue(t, any);
            }
            if let Some((p, t)) = drop {
                self.drop_glue(p.clone(), t);
            }
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        }
        let (cd, cdesc) = self.any_parts(Operand::Copy(c.clone()), any);
        let tag = self.any_tag_of(cdesc.clone());
        let null = cint(TAG_NULL as i128, Ty::U64);
        let trapped = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, null));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(trapped, yes, no);
        // An `apply` trap on the chain: `[PROXY_APPLY](thisArg, args)`.
        self.switch_to(yes);
        // The member of an `AnyCall` slot (`o.p(args)`, its object owned as `this`) whose trap
        // may throw: given back uncalled, so the caller calls it where the error can be caught
        // (`ST_PROXY_TRAP`, `proxy_trap_member`); the arguments stay the caller's.
        if let (ProxyThis::Owned(t), Some((f, fty))) = (&this, drop) {
            if fty == any && self.proxy_apply_throws() {
                let outp = self.any_out(out);
                self.assign(outp, Rvalue::Use(Operand::Copy(f.clone())));
                self.drop_glue(t.clone(), any);
                self.drop_glue(c.clone(), any);
                self.ret_status(ST_PROXY_TRAP);
                self.switch_to(no);
                return self.proxy_callee_call((cd, cdesc, c), this, (argv, argc, out), drop);
            }
        }
        let tv = match &this {
            ProxyThis::Owned(t) => t.clone(),
            ProxyThis::Borrowed(a) => {
                let held = self.deref_param(*a, any);
                let v = self.share_value(Operand::Copy(held), any);
                Place::local(self.copy_to_temp(v, avt))
            }
            ProxyThis::Undefined => {
                let imp = self.cx.hir.any_impl.unwrap_or(0);
                let u = self.dynamic_undefined_moved(imp, any);
                Place::local(self.copy_to_temp(u, avt))
            }
        };
        let (arr, arr_ty) = self.argv_array(argv, argc);
        let outp = self.any_out(out);
        let args = vec![(tv, any), (arr, arr_ty)];
        let st = match self.proxy_invoke(velt_common::std_key!(proxy_apply), data, ty, args, &outp)
        {
            true => ST_OK,
            false => ST_UNSUPPORTED,
        };
        self.drop_glue(c.clone(), any);
        if let Some((p, t)) = drop {
            self.drop_glue(p.clone(), t);
        }
        self.ret_status(st);
        self.switch_to(no);
        self.proxy_callee_call((cd, cdesc, c), this, (argv, argc, out), drop)
    }

    /// The rest of [`proxy_apply_call`](Self::proxy_apply_call) when no proxy on the chain has
    /// an `apply` trap: the function at its end (`cd`, `cdesc`, the `any` `c` it was read into)
    /// called with the same `this`. Ends the block, returning the call's status.
    fn proxy_callee_call(
        &mut self,
        (cd, cdesc, c): (Operand, Operand, Place),
        this: ProxyThis,
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
        drop: Option<(&Place, TyId)>,
    ) {
        let any = self.cx.any_ty();
        // A function (or `undefined`): its own call, with the same `this`.
        let [a0, a1, a2] = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let this_addr = match &this {
            ProxyThis::Owned(t) => Some(self.addr(t.clone())),
            ProxyThis::Borrowed(a) => Some(Operand::Copy(Place::local(*a))),
            ProxyThis::Undefined => None,
        };
        let via_this = this_addr.and_then(|t| {
            let parts = (cd.clone(), cdesc.clone(), t);
            self.any_apply_this_call(parts, (a0.clone(), a1.clone(), a2.clone()))
        });
        let st = match via_this {
            Some(st) => st,
            None => {
                let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
                self.any_slot(cdesc, SLOT_APPLY, vec![cd, a0, a1, a2], p)
            }
        };
        self.drop_glue(c, any);
        if let ProxyThis::Owned(t) = this {
            self.drop_glue(t, any);
        }
        if let Some((p, t)) = drop {
            self.drop_glue(p.clone(), t);
        }
        self.terminate(Terminator::Return(st));
    }

    /// In the `AnyCall` slot of a proxy (`data`, of type `ty`), after `[PROXY_GET](key, receiver)`
    /// answered `f` (`read`: owned, and its descriptor), which ran the handler's `get` trap, or
    /// for a handler without `get`, `set` and `has` traps (`read` is `None`): `p.call(...)`,
    /// `p.apply(...)` and `p.bind(...)` where `f` is `undefined` (what a function's `call` reads
    /// as in Velt, JavaScript's `Function.prototype.call`) and `p` is a function. When a proxy on
    /// the chain has an `apply` trap (`[PROXY_CALLEE]` is `null`) that is
    /// `[PROXY_FN_METHOD](key, args)`, which calls the proxy; else the same call of the function
    /// at the end of the chain (its `AnyCall` slot). Continues in the block for the other keys
    /// and values.
    pub(super) fn proxy_fn_keys(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
        read: Option<(&Place, &Operand)>,
    ) {
        let names: Vec<&str> = (["call", "apply", "bind"].into_iter())
            .filter(|n| self.cx.any_called(n))
            .collect();
        if names.is_empty() {
            return;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let rest = self.new_block();
        let undef = cint(TAG_UNDEFINED as i128, Ty::U64);
        if let Some((_, fdesc)) = read {
            let ftag = self.any_tag_of(fdesc.clone());
            let unread = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ftag, undef.clone()));
            let keys = self.new_block();
            self.branch(unread, keys, rest);
            self.switch_to(keys);
        }
        let f = read.map(|(f, _)| f.clone());
        for name in names {
            let next = self.on_key(key, name);
            let c = Place::local(self.temp(avt));
            if !self.proxy_invoke(velt_common::std_key!(proxy_callee), data, ty, vec![], &c) {
                self.goto(rest);
                self.switch_to(next);
                continue;
            }
            let (cd, cdesc) = self.any_parts(Operand::Copy(c.clone()), any);
            let tag = self.any_tag_of(cdesc.clone());
            let null = cint(TAG_NULL as i128, Ty::U64);
            let trapped = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), null));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(trapped, yes, no);
            // An `apply` trap on the chain: `[PROXY_FN_METHOD](key, args)`.
            self.switch_to(yes);
            let k = self.proxy_key(super::any_proxy::ProxyKey::Str(key));
            let (arr, arr_ty) = self.argv_array(argv, argc);
            let outp = self.any_out(out);
            let args = vec![(k, any), (arr, arr_ty)];
            let m = velt_common::std_key!(proxy_fn_method);
            let st = match self.proxy_invoke(m, data, ty, args, &outp) {
                true => ST_OK,
                false => ST_UNSUPPORTED,
            };
            if let Some(f) = &f {
                self.drop_glue(f.clone(), any);
            }
            self.ret_status(st);
            // No function (`undefined`): the read's own `TypeError`.
            self.switch_to(no);
            let none = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef.clone()));
            let (nofn, fun) = (self.new_block(), self.new_block());
            self.branch(none, nofn, fun);
            self.switch_to(nofn);
            self.goto(rest);
            // The function at the end of the chain: its own `call` / `apply` / `bind`.
            self.switch_to(fun);
            let a = [key, argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
            let mut args = vec![cd];
            args.extend(a);
            let p = vec![Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
            let st = self.any_slot(cdesc, SLOT_CALL, args, p);
            self.drop_glue(c, any);
            if let Some(f) = &f {
                self.drop_glue(f.clone(), any);
            }
            self.terminate(Terminator::Return(st));
            self.switch_to(next);
        }
        self.goto(rest);
        self.switch_to(rest);
    }

    /// In an `AnyCall` slot, after reading the member `f` (owned, of the dynamic type `fty`; `any`
    /// parts `fd`, `fdesc`) for a call on the object `data` (of type `pty`): when `f` is a proxy,
    /// its call with the object as `this`. Continues in the block for any other `f`.
    pub(super) fn proxy_method_call(
        &mut self,
        (f, fty, fd, fdesc): (&Place, TyId, &Operand, &Operand),
        (data, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        pty: TyId,
    ) {
        let Some(proxy) = self.cx.prelude_proxy_ty() else {
            return;
        };
        let is_p = self.desc_is_proxy(fdesc.clone(), proxy);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_p, yes, no);
        self.switch_to(yes);
        let fl = self.copy_to_temp(fd.clone(), Ty::Ptr);
        let r = self.proxy_receiver(data, pty);
        let call = (argv, argc, out);
        self.proxy_apply_call((fl, proxy), ProxyThis::Owned(r), call, Some((f, fty)));
        self.switch_to(no);
    }

    /// In `AnyApplyThis`'s glue, for a value at `data` with the descriptor `desc` and `this` at
    /// the address `this`: when it is a proxy, its call with that `this`. Continues in the block
    /// for any other value.
    pub(super) fn proxy_apply_this(
        &mut self,
        (data, desc, this): (vir::Local, Operand, vir::Local),
        (argv, argc, out): (vir::Local, vir::Local, vir::Local),
    ) {
        let Some(proxy) = self.cx.prelude_proxy_ty() else {
            return;
        };
        let is_p = self.desc_is_proxy(desc, proxy);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_p, yes, no);
        self.switch_to(yes);
        let call = (argv, argc, out);
        self.proxy_apply_call((data, proxy), ProxyThis::Borrowed(this), call, None);
        self.switch_to(no);
    }

    /// `typeof` of an `any` whose tag says `"object"` (`data`, `desc`), into `out`: `"function"`
    /// for a proxy of a function (`[PROXY_IS_FUNCTION]`), in a program that has `Proxy`. Continues
    /// in the block for any other value.
    pub(super) fn proxy_typeof(
        &mut self,
        (data, desc): (Operand, Operand),
        out: &Place,
        done: vir::BlockId,
    ) {
        let Some(proxy) = self.cx.prelude_proxy_ty() else {
            return;
        };
        let is_p = self.desc_is_proxy(desc, proxy);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_p, yes, no);
        self.switch_to(yes);
        let dl = self.copy_to_temp(data, Ty::Ptr);
        let key = velt_common::std_key!(proxy_is_function);
        let Some(is_fn) = self.proxy_invoke_typed(key, dl, proxy) else {
            self.goto(no);
            self.switch_to(no);
            return;
        };
        let fun = self.new_block();
        self.branch(is_fn, fun, no);
        self.switch_to(fun);
        let s = self.str_lit("function");
        self.assign(out.clone(), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(no);
    }

    /// Before the slot call of `f(args)` on the `any` (`data`, `desc`) with the owned arguments
    /// at `argv` and the result at the address `out`: when this body routes the `apply` trap's
    /// errors (`[PROXY_APPLY]` throws), a branch for a proxy whose call runs a trap
    /// (`[PROXY_CALLEE]` is `null`) that calls `[PROXY_APPLY](thisArg, args)` directly, as a
    /// call of a throwing function: `thisArg` a share of the `any` at the address `this` (an
    /// `AnyApplyThis` call, `o[k](x)`), else `undefined`. The slot call follows in the other
    /// branch; pass its status to [`proxy_apply_join`](Self::proxy_apply_join). `None`: no
    /// branch.
    pub(super) fn proxy_apply_route(
        &mut self,
        (data, desc, this): (&Operand, &Operand, Option<&Operand>),
        (argv, argc, out): (&Operand, &Operand, &Operand),
    ) -> Option<(vir::BlockId, vir::Local)> {
        if self.dead() {
            return None;
        }
        let (pty, r) = self.proxy_route(velt_common::std_key!(proxy_apply))?;
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let st = self.temp(Ty::U8);
        let is_p = self.desc_is_proxy(desc.clone(), pty);
        let (yes, slot, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_p, yes, slot);
        self.switch_to(yes);
        let obj = self.copy_to_temp(data.clone(), Ty::Ptr);
        let c = Place::local(self.temp(avt));
        if !self.proxy_invoke(velt_common::std_key!(proxy_callee), obj, pty, vec![], &c) {
            self.goto(slot);
            self.switch_to(slot);
            return Some((done, st));
        }
        let (_, cdesc) = self.any_parts(Operand::Copy(c.clone()), any);
        let tag = self.any_tag_of(cdesc);
        let null = cint(TAG_NULL as i128, Ty::U64);
        let trapped = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, null));
        let (direct, other) = (self.new_block(), self.new_block());
        self.branch(trapped, direct, other);
        self.switch_to(other);
        self.drop_glue(c.clone(), any);
        self.goto(slot);
        self.switch_to(direct);
        self.drop_glue(c, any);
        let this_arg = match this {
            Some(t) => {
                let tp = self.operand_place(t.clone(), Ty::Ptr);
                self.share_value(Operand::Copy(proj(&tp, Proj::Deref(avt))), any)
            }
            None => {
                let imp = self.cx.hir.any_impl.unwrap_or(0);
                self.dynamic_undefined_moved(imp, any)
            }
        };
        let this = Place::local(self.copy_to_temp(this_arg, avt));
        let av = self.copy_to_temp(argv.clone(), Ty::Ptr);
        let ac = self.copy_to_temp(argc.clone(), Ty::U64);
        let (arr, arr_ty) = self.argv_array(av, ac);
        let v = self.proxy_direct_call(&r, obj, pty, vec![(this, any), (arr, arr_ty)]);
        let op = self.operand_place(out.clone(), Ty::Ptr);
        let outp = proj(&op, Proj::Deref(avt));
        self.any_box_with(v, r.ret, &outp, true);
        self.assign(Place::local(st), Rvalue::Use(cint(ST_OK, Ty::U8)));
        self.goto(done);
        self.switch_to(slot);
        Some((done, st))
    }

    /// After the slot call of `f(args)` (its status `st`): the join of
    /// [`proxy_apply_route`](Self::proxy_apply_route)'s branches, and the status of the call.
    pub(super) fn proxy_apply_join(
        &mut self,
        routed: Option<(vir::BlockId, vir::Local)>,
        st: Operand,
    ) -> Operand {
        let Some((done, l)) = routed else {
            return st;
        };
        if !self.dead() {
            self.assign(Place::local(l), Rvalue::Use(st));
            self.goto(done);
        }
        self.switch_to(done);
        Operand::Copy(Place::local(l))
    }

    /// Does the program's `[PROXY_APPLY]` throw (an `apply` trap that may throw)? Then an
    /// `AnyCall` slot gives a member that is a proxy with a trap back to its caller
    /// (`ST_PROXY_TRAP`, [`proxy_trap_member`](Self::proxy_trap_member)) rather than call it
    /// from glue, where nothing catches its error.
    pub(super) fn proxy_apply_throws(&mut self) -> bool {
        let Some(pty) = self.cx.prelude_proxy_ty() else {
            return false;
        };
        let Some((d, _)) = self.plain_adt(pty) else {
            return false;
        };
        let name = velt_common::std_key!(proxy_apply);
        let m = (self.dyn_members_of(d).into_iter())
            .find(|m| m.name == name && m.kind == velt_sema::hir::DynMemberKind::Method);
        m.is_some_and(|m| self.ready(pty, &m).is_some_and(|r| r.throws.is_some()))
    }

    /// The slot call of `o.k(args)` (an `AnyCall` of the `any` `data`, `desc`, with the key
    /// string at the address `key`; the owned arguments at `argv`; the result in the local
    /// `out`), and its status.
    pub(super) fn member_call_slot(
        &mut self,
        (data, desc, key): (&Operand, &Operand, &Operand),
        (argv, argc, out): (&Operand, &Operand, vir::Local),
    ) -> Operand {
        let oa = self.addr(Place::local(out));
        let a = [data, key, argv, argc, &oa].map(|x| x.clone()).to_vec();
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(desc.clone(), SLOT_CALL, a, p);
        self.proxy_trap_member((data, desc), st, (argv, argc, out))
    }

    /// After the slot call of `o.k(args)` ([`member_call_slot`](Self::member_call_slot)) gave
    /// the status `st`: a member that is a proxy whose `apply` trap may throw comes back
    /// uncalled (`ST_PROXY_TRAP`: the proxy in `out`, the arguments still the call's;
    /// `proxy_apply_call`). It is called here with `o` as its `thisArg`: directly in a body that
    /// routes the trap's errors, so they reach its `catch`
    /// ([`proxy_apply_route`](Self::proxy_apply_route)), else through `AnyApplyThis`. The
    /// status of the call.
    fn proxy_trap_member(
        &mut self,
        (data, desc): (&Operand, &Operand),
        st: Operand,
        (argv, argc, out): (&Operand, &Operand, vir::Local),
    ) -> Operand {
        if self.dead() || !self.proxy_apply_throws() {
            return st;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let stl = self.temp(Ty::U8);
        self.assign(Place::local(stl), Rvalue::Use(st.clone()));
        // The proxy, owned once taken from `out`: dropped at the end of the scope, or when the
        // trap's error leaves it.
        let p = Place::local(self.temp(avt));
        let taken = self.temp(Ty::Bool);
        let no = Operand::Const(vir::Const::Bool(false), Ty::Bool);
        self.assign(Place::local(taken), Rvalue::Use(no));
        self.own_flagged(p.clone(), any, taken);
        let trap_st = cint(ST_PROXY_TRAP, Ty::U8);
        let is_trap = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, st, trap_st));
        let (trap, done) = (self.new_block(), self.new_block());
        self.branch(is_trap, trap, done);
        self.switch_to(trap);
        self.assign(p.clone(), Rvalue::Use(Operand::Copy(Place::local(out))));
        let yes = Operand::Const(vir::Const::Bool(true), Ty::Bool);
        self.assign(Place::local(taken), Rvalue::Use(yes));
        // `this`: the receiver's parts as a borrowed `any` (not dropped here).
        let recv = Place::local(self.temp(avt));
        self.assign(proj(&recv, Proj::Field(0)), Rvalue::Use(data.clone()));
        self.assign(proj(&recv, Proj::Field(1)), Rvalue::Use(desc.clone()));
        let this = self.addr(recv);
        let (pd, pdesc) = self.any_parts(Operand::Copy(p), any);
        let oa = self.addr(Place::local(out));
        let routed = self.proxy_apply_route((&pd, &pdesc, Some(&this)), (argv, argc, &oa));
        let parts = (pd.clone(), pdesc.clone(), this);
        let call = (argv.clone(), argc.clone(), oa.clone());
        let cst = match self.any_apply_this_call(parts, call) {
            Some(s) => s,
            None => {
                let a = vec![pd, argv.clone(), argc.clone(), oa];
                let types = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
                self.any_slot(pdesc, SLOT_APPLY, a, types)
            }
        };
        let cst = self.proxy_apply_join(routed, cst);
        self.assign(Place::local(stl), Rvalue::Use(cst));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(stl))
    }

    /// In `Reflect.get` (std/lang/proxy/reflect.velt), after the read of the member at the
    /// address `key` into the `any` at `out` gave the status `st`: `call`, `apply` and `bind`,
    /// which a function's read can't answer (JavaScript's `Function.prototype` methods, no value
    /// here), are `undefined`. A call of one read through a proxy runs it (proxy_apply.rs
    /// `proxy_fn_keys`). The status of the read.
    pub(super) fn reflect_fn_method_read(
        &mut self,
        st: Operand,
        key: &Operand,
        out: &Operand,
    ) -> Operand {
        let stl = self.temp(Ty::U8);
        self.assign(Place::local(stl), Rvalue::Use(st.clone()));
        let failed = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, st, cint(ST_OK, Ty::U8)));
        let (bad, done) = (self.new_block(), self.new_block());
        self.branch(failed, bad, done);
        self.switch_to(bad);
        let kl = self.copy_to_temp(key.clone(), Ty::Ptr);
        let found = self.new_block();
        for name in ["call", "apply", "bind"] {
            let next = self.on_key(kl, name);
            self.goto(found);
            self.switch_to(next);
        }
        self.goto(done);
        self.switch_to(found);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let u = self.dynamic_undefined_moved(imp, any);
        let op = self.operand_place(out.clone(), Ty::Ptr);
        self.assign(proj(&op, Proj::Deref(avt)), Rvalue::Use(u));
        self.assign(Place::local(stl), Rvalue::Use(cint(ST_OK, Ty::U8)));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(stl))
    }
}
