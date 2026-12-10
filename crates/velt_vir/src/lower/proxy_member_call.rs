//! `o.m(args)` through `any` on a proxy with traps, called at the call site (#4656;
//! hir_encodings.md "Proxy and Reflect"). The proxy's `AnyCall` slot reads `m` with
//! `[PROXY_GET](key, receiver)` and then runs what it answered: an array method (`ArrayMethod`)
//! as `[PROXY_ARRAY_CALL](method, args, receiver)`, anything else with `o` as `this`
//! (any_proxy.rs `proxy_call_body`). An error those methods throw (the `get` trap's, a trap's
//! during the array method, the method's own `TypeError`s) would end the process from the slot.
//!
//! So in a user function, where `[PROXY_GET]` throws, or `[PROXY_ARRAY_CALL]` does and `m` is an
//! array method's name (`PROXY_ARRAY_METHODS`), a call whose error has somewhere to go (a
//! `catch` around it, or out of a function that throws) tests for a proxy with traps (not
//! `[PROXY_PLAIN]`) and runs those steps itself, calling the methods directly
//! ([`proxy_call_to`](FnLower::proxy_call_to)): an error goes where a `throw` there would when
//! its type holds it, else it is reported as uncaught (the slot panics on std's `TypeError`s,
//! proxy_throws.rs `finish_ready_call`). velt_sema counts only what the traps throw, at such a
//! call in a body whose error type is inferred or in a `try` of the body with a `catch`
//! (`any_op`, `proxy_call_traps`), as it does for a trap's error from `p.x`; another error (a
//! `TypeError` of the array algorithm) is not counted, and a `catch` takes it when it takes that
//! class, as a missing method's (any_not_fn.rs): one that only the counted traps' errors make
//! more than `never` does (sema `proxy_call_catch_type`). What `m` read when it is no array
//! method is called as `proxy_trap_member` calls a member: a proxy whose `apply` trap throws
//! directly (`proxy_apply_route`), else through `AnyApplyThis`. `call`, `apply` and `bind`
//! (`PROXY_FN_KEYS`), other values and plain proxies take the slot, as before.

use velt_sema::hir::{self, TyId};

use super::any_member::{SLOT_APPLY, ST_OK};
use super::any_proxy::ProxyKey;
use super::any_ready::Ready;
use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The call of `any_call` (any_member.rs): `o.k(args)` (the key `key` at the address `ka`),
    /// or `f(args)` / `o[k](args)` (`this` the address of the `any` `o`) on the `any` `data`,
    /// `desc`; the owned arguments at `argv`, the result into the local `out`. Its status.
    pub(super) fn any_call_status(
        &mut self,
        (key, ka, this): (Option<&hir::Expr>, Option<&Operand>, Option<Operand>),
        (data, desc): (Operand, Operand),
        (argv, argc, out): (Operand, Operand, vir::Local),
    ) -> Operand {
        let oa = self.addr(Place::local(out));
        // `f(args)` / `o[k](args)` of a proxy whose `apply` trap may throw: the trap called
        // directly (with `o` as `this`), so its error reaches the caller's `catch` (proxy_apply.rs).
        // `o.m(args)` of a proxy with traps whose `get` trap or array method may throw: its steps
        // run here, so their errors reach the caller's `catch` (module docs).
        // `o[k](args)` where `o[k]` is an array method (`p["push"](x)`): likewise.
        let array_routed = match (ka, &this) {
            (None, Some(t)) => self.array_method_this_route((&data, &desc, t), (&argv, &argc, &oa)),
            _ => None,
        };
        let routed = match (ka, key) {
            (Some(ka), Some(k)) => {
                self.proxy_member_route(k, (&data, &desc, ka), (&argv, &argc, out))
            }
            _ => self.proxy_apply_route((&data, &desc, this.as_ref()), (&argv, &argc, &oa)),
        };
        let st = match ka {
            // The slot call; a proxy member whose trap may throw is called here (proxy_apply.rs).
            // Behind a route, what the slot path owns (a proxy member taken from `out`, with its
            // drop flag) is dropped before the paths join: the routed path never set the flag.
            Some(ka) if routed.is_some() => {
                self.push_scope(ScopeKind::Block);
                let st = self.member_call_slot((&data, &desc, ka), (&argv, &argc, out));
                let st = self.copy_to_temp(st, Ty::U8);
                self.pop_scope();
                Operand::Copy(Place::local(st))
            }
            Some(ka) => self.member_call_slot((&data, &desc, ka), (&argv, &argc, out)),
            None => {
                let via_this = match this {
                    Some(t) => {
                        let parts = (data.clone(), desc.clone(), t);
                        let call = (argv.clone(), argc.clone(), oa.clone());
                        self.any_apply_this_call(parts, call)
                    }
                    None => None,
                };
                match via_this {
                    Some(st) => st,
                    None => {
                        let a = vec![data, argv, argc, oa];
                        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
                        self.any_slot(desc, SLOT_APPLY, a, p)
                    }
                }
            }
        };
        let st = self.proxy_apply_join(routed, st);
        self.proxy_apply_join(array_routed, st)
    }

    /// Before the slot call of `o.k(args)` (an `AnyCall` of the `any` `data`, `desc`, its key
    /// `key`, at the address `ka`; the owned arguments at `argv`; the result into the local
    /// `out`): when this user function routes the errors of the steps above (module docs), a
    /// branch for a proxy with traps that runs them here. The slot call follows in the other
    /// branch; pass its status to [`proxy_apply_join`](Self::proxy_apply_join). `None`: no branch.
    pub(super) fn proxy_member_route(
        &mut self,
        key: &hir::Expr,
        (data, desc, ka): (&Operand, &Operand, &Operand),
        (argv, argc, out): (&Operand, &Operand, vir::Local),
    ) -> Option<(vir::BlockId, vir::Local)> {
        use velt_common::std_modules::{PROXY_ARRAY_METHODS, PROXY_FN_KEYS};
        if self.dead() || !self.user_body || !self.proxy_routes {
            return None;
        }
        let hir::ExprKind::Lit(hir::Lit::Str(name)) = &key.kind else {
            return None;
        };
        if PROXY_FN_KEYS.contains(&name.as_str()) {
            return None;
        }
        let (pty, get) = self.proxy_method_ready(velt_common::std_key!(proxy_get))?;
        let array_throws = PROXY_ARRAY_METHODS.contains(&name.as_str())
            && self
                .proxy_method_ready(velt_common::std_key!(proxy_array_call))
                .is_some_and(|(_, r)| r.throws.is_some());
        if get.throws.is_none() && !array_throws {
            return None;
        }
        // Where an error would be uncaught anyway, the slot reports it as well.
        let to = self.thrown_to()?;
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let st = self.temp(Ty::U8);
        let is_p = self.desc_is_proxy(desc.clone(), pty);
        let (yes, slot, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_p, yes, slot);
        self.switch_to(yes);
        let obj = self.copy_to_temp(data.clone(), Ty::Ptr);
        let Some(plain) = self.proxy_invoke_typed(velt_common::std_key!(proxy_plain), obj, pty)
        else {
            self.goto(slot);
            self.switch_to(slot);
            return Some((done, st));
        };
        let trapped = self.new_block();
        self.branch(plain, slot, trapped);
        self.switch_to(trapped);
        // The arguments, moved into an array this scope owns: freed with them when an error
        // leaves before a call takes them.
        self.push_scope(ScopeKind::Block);
        let av = self.copy_to_temp(argv.clone(), Ty::Ptr);
        let ac = self.copy_to_temp(argc.clone(), Ty::U64);
        let (arr, arr_ty) = self.argv_array(av, ac);
        let held = self.temp(Ty::Bool);
        self.assign(
            Place::local(held),
            Rvalue::Use(Operand::Const(vir::Const::Bool(true), Ty::Bool)),
        );
        self.own_flagged(arr.clone(), arr_ty, held);
        // `m`, read through the `get` trap; owned by the scope.
        let kl = self.copy_to_temp(ka.clone(), Ty::Ptr);
        let k = self.proxy_key(ProxyKey::Str(kl));
        let recv = self.proxy_receiver(obj, pty);
        let fv = self.proxy_call_to(&get, (obj, pty), vec![(k, any), (recv, any)], to);
        let f = Place::local(self.temp(avt));
        self.any_box_with(fv, get.ret, &f, true);
        self.own_place(f.clone(), any);
        let end = self.new_block();
        let (fd, fdesc) = self.any_parts(Operand::Copy(f.clone()), any);
        // An array method, also one read under another name.
        if let Some(m) = self.array_method_ty() {
            let at = (&arr, arr_ty, held);
            self.array_member_call((obj, pty, to), (&f, &fdesc, m), at, (out, st, end));
        }
        // Any other value: called with `o` as `this`; the call takes the arguments.
        let elems = self.content(&arr, arr_ty);
        let n = self.copy_to_temp(Operand::Copy(proj(&elems, Proj::Field(1))), Ty::U64);
        self.assign(proj(&elems, Proj::Field(1)), Rvalue::Use(cint(0, Ty::U64)));
        let (fargv, fargc) = (
            Operand::Copy(proj(&elems, Proj::Field(0))),
            Operand::Copy(Place::local(n)),
        );
        let recv = Place::local(self.temp(avt));
        self.assign(proj(&recv, Proj::Field(0)), Rvalue::Use(data.clone()));
        self.assign(proj(&recv, Proj::Field(1)), Rvalue::Use(desc.clone()));
        let this = self.addr(recv);
        let oa = self.addr(Place::local(out));
        let routed = self.proxy_apply_route((&fd, &fdesc, Some(&this)), (&fargv, &fargc, &oa));
        let parts = (fd.clone(), fdesc.clone(), this);
        let call = (fargv.clone(), fargc.clone(), oa.clone());
        let cst = match self.any_apply_this_call(parts, call) {
            Some(s) => s,
            None => {
                let a = vec![fd, fargv, fargc, oa];
                let types = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
                self.any_slot(fdesc, SLOT_APPLY, a, types)
            }
        };
        let cst = self.proxy_apply_join(routed, cst);
        self.assign(Place::local(st), Rvalue::Use(cst));
        self.goto(end);
        self.switch_to(end);
        self.pop_scope();
        self.goto(done);
        self.switch_to(slot);
        Some((done, st))
    }

    /// The error type of what an error thrown here goes to: the innermost `catch` around it,
    /// else the function's error type. `None` where it would be uncaught, or the function
    /// throws nothing.
    fn thrown_to(&mut self) -> Option<TyId> {
        let scopes = self.scopes.iter().enumerate().rev();
        let mut open = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        let to = open.find_map(|(_, s)| match s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(ty)),
            ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(None),
            _ => None,
        });
        match to {
            Some(t) => t,
            None => self.throws,
        }
    }

    /// Can an error of type `to` hold every error of type `from` (a union's members each)?
    fn holds_errors(&mut self, to: TyId, from: TyId) -> bool {
        if to == from || !self.cx.is_union(from) {
            return self.takes_error(to, from);
        }
        let n = self.union_len(from);
        let members: Vec<TyId> = (0..n).map(|k| self.cx.variant_tys(from, k)[0]).collect();
        members.into_iter().all(|m| self.takes_error(to, m))
    }

    /// Call the method `r` of the object `obj` (of the class type `pty`: a `Proxy`, or an
    /// `ArrayMethod`) with the owned `args` ([`proxy_direct_call`](Self::proxy_direct_call)), its
    /// errors going where a `throw` here would, to an error of type `to`: all of them when `to`
    /// holds them, else those of the classes `to` holds, the rest reported as uncaught (widen.rs
    /// `any_error_into`), as the call slot would. Its result, owned.
    fn proxy_call_to(
        &mut self,
        r: &Ready,
        (obj, pty): (vir::Local, TyId),
        args: Vec<(Place, TyId)>,
        to: TyId,
    ) -> Operand {
        let Some(e) = r.throws.filter(|&e| !self.holds_errors(to, e)) else {
            return self.proxy_direct_call(r, obj, pty, args);
        };
        let vt = self.cx.ty(e);
        let caught = self.new_local(vt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: e,
        });
        let v = self.proxy_direct_call(r, obj, pty, args);
        self.scopes.pop();
        let next = self.new_block();
        self.goto(next);
        self.switch_to(handler);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let boxed = Place::local(self.temp(avt));
        self.any_into(Operand::Copy(Place::local(caught)), e, any, &boxed);
        let err = self.any_error_into(Operand::Copy(boxed), to);
        self.route_error(err, to);
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(next);
        v
    }

    /// In [`proxy_member_route`](Self::proxy_member_route), after `m` was read into `f` (owned
    /// by the scope; its descriptor `fdesc`): when `f` is an `ArrayMethod` (`m`),
    /// `[PROXY_ARRAY_CALL](f, args, receiver)` on the proxy `obj` (of type `pty`), its errors
    /// going to an error of type `to` ([`proxy_call_to`](Self::proxy_call_to)). The arguments
    /// array `arr` (of type `arr_ty`, owned while `held`) moves into the call. Its result into
    /// the local `out`, `ST_OK` into `st`, then on to `end`. Continues in the block for any other
    /// `f`.
    fn array_member_call(
        &mut self,
        (obj, pty, to): (vir::Local, TyId, TyId),
        (f, fdesc, m): (&Place, &Operand, TyId),
        (arr, arr_ty, held): (&Place, TyId, vir::Local),
        (out, st, end): (vir::Local, vir::Local, vir::BlockId),
    ) {
        let Some((_, r)) = self.proxy_method_ready(velt_common::std_key!(proxy_array_call)) else {
            return;
        };
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let mdesc = self.vtable_addr(VtableKey::Impl(imp, m));
        let is_m = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, fdesc.clone(), mdesc));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is_m, yes, no);
        self.switch_to(yes);
        let fs = self.share_value(Operand::Copy(f.clone()), any);
        let fs = Place::local(self.copy_to_temp(fs, avt));
        let no_held = Operand::Const(vir::Const::Bool(false), Ty::Bool);
        self.assign(Place::local(held), Rvalue::Use(no_held));
        let recv = self.proxy_receiver(obj, pty);
        let args = vec![(fs, any), (arr.clone(), arr_ty), (recv, any)];
        let v = self.proxy_call_to(&r, (obj, pty), args, to);
        let outp = Place::local(out);
        self.any_box_with(v, r.ret, &outp, true);
        self.assign(Place::local(st), Rvalue::Use(cint(ST_OK, Ty::U8)));
        self.goto(end);
        self.switch_to(no);
    }

    /// Before the `AnyApplyThis` call of `f(args)` (`o[k](args)`: the `any` `data`, `desc`,
    /// with `this` the `any` at the address `this`; the owned arguments at `argv`; the result
    /// at the address `out`) in a user function: when `f` may be an `ArrayMethod`
    /// (`p["push"](x)`) whose `[THIS_FN_APPLY]` throws and the error has somewhere to go, a
    /// branch that calls it directly with a share of `*this` ([`proxy_call_to`](Self::proxy_call_to)).
    /// The glue call follows in the other branch; pass its status to
    /// [`proxy_apply_join`](Self::proxy_apply_join). `None`: no branch.
    pub(super) fn array_method_this_route(
        &mut self,
        (data, desc, this): (&Operand, &Operand, &Operand),
        (argv, argc, out): (&Operand, &Operand, &Operand),
    ) -> Option<(vir::BlockId, vir::Local)> {
        if self.dead() || !self.user_body || !self.proxy_routes {
            return None;
        }
        let m = self.array_method_ty()?;
        let r = self.method_ready(m, velt_common::std_key!(this_fn_apply))?;
        r.throws?;
        let to = self.thrown_to()?;
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let st = self.temp(Ty::U8);
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let mdesc = self.vtable_addr(VtableKey::Impl(imp, m));
        let is_m = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), mdesc));
        let (yes, slot, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_m, yes, slot);
        self.switch_to(yes);
        let obj = self.copy_to_temp(data.clone(), Ty::Ptr);
        let tp = self.operand_place(this.clone(), Ty::Ptr);
        let tv = self.share_value(Operand::Copy(proj(&tp, Proj::Deref(avt))), any);
        let this_arg = Place::local(self.copy_to_temp(tv, avt));
        let av = self.copy_to_temp(argv.clone(), Ty::Ptr);
        let ac = self.copy_to_temp(argc.clone(), Ty::U64);
        let (arr, arr_ty) = self.argv_array(av, ac);
        let v = self.proxy_call_to(&r, (obj, m), vec![(this_arg, any), (arr, arr_ty)], to);
        let op = self.operand_place(out.clone(), Ty::Ptr);
        let outp = proj(&op, Proj::Deref(avt));
        self.any_box_with(v, r.ret, &outp, true);
        self.assign(Place::local(st), Rvalue::Use(cint(ST_OK, Ty::U8)));
        self.goto(done);
        self.switch_to(slot);
        Some((done, st))
    }
}
