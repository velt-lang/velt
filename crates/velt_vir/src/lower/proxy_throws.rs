//! Errors thrown by a proxy's traps (issue #1174; hir_encodings.md "Proxy and Reflect"). A trap
//! may throw, as in JavaScript: velt_sema infers what the `Proxy` methods of std/lang/proxy/index.velt
//! throw from the closures stored into `ProxyHandler`'s traps, and an operation on `any` in a
//! user module (or in std/proxy, whose `Reflect` functions reach a target that may be a proxy)
//! throws what the method it runs on a proxy throws (velt_sema's `any_op`):
//!
//! | operation | method |
//! |---|---|
//! | `AnyGet` / `AnyIndex` | `[PROXY_GET](key, receiver)` |
//! | `AnySet` / `AnySetIndex` | `[PROXY_SET](key, value, receiver)` |
//! | `AnyHas` | `[PROXY_HAS](key)` |
//! | `AnyKeys` | `[PROXY_KEYS]()` |
//! | `AnyApply` | `[PROXY_APPLY](undefined, args)` where `[PROXY_CALLEE]()` is `null` (proxy_apply.rs) |
//!
//! When that method throws, such an operation in a user function first tests whether the value
//! holds a `Proxy` (its descriptor is the `Proxy` class's table) and then calls the method
//! directly, as a call of a throwing function: its error goes to the innermost `catch` or
//! leaves the function (errors.rs), like any other. Other values take the descriptor slot as
//! before. When no trap of the program throws, nothing here changes the code.
//!
//! Everywhere else a `Proxy` method is called from (descriptor slots, typed proxies, printing,
//! JSON, the standard library), its error ends the process with Node's `Uncaught …` report, as
//! an error nothing catches does (stage 2 of #1174 routes those too).

use velt_sema::hir::{self, DynMemberKind, TyId, TyKind};

use super::any_proxy::{ProxyKey, PRELUDE_PROXY};
use super::any_ready::Ready;
use super::glue::VtableKey;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{ice, FnLower, ScopeKind};
use crate::lower::record::Overview;
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

impl super::Cx<'_> {
    /// The prelude's `Proxy` class type, when the program has loaded it.
    pub(super) fn prelude_proxy_ty(&mut self) -> Option<TyId> {
        crate::lower::record::answer("prelude_proxy_ty", (), |o| self.find_prelude_proxy_ty(o))
    }

    fn find_prelude_proxy_ty(&mut self, o: Overview<'_>) -> Option<TyId> {
        if let Some(t) = self.prelude_proxy {
            return t;
        }
        let d = (self.hir.all_defs(o).iter())
            .position(|d| matches!(d, hir::Def::Adt(a) if !a.absent && a.name == PRELUDE_PROXY));
        let t = d.map(|d| self.intern(TyKind::Adt(hir::DefId(d as u32), vec![])));
        self.prelude_proxy = Some(t);
        t
    }
}

impl FnLower<'_, '_> {
    /// A call of the `Proxy` method `r` from glue or from code whose operations don't route a
    /// trap's error (module docs): an error it throws ends the process as uncaught.
    pub(super) fn finish_ready_call(
        &mut self,
        callee: Callee,
        argv: Vec<Operand>,
        r: &Ready,
    ) -> Operand {
        let Some(e) = r.throws.filter(|_| !self.slot_catch) else {
            // In a slot catching the error, the scope it pushed takes it (any_threw.rs).
            return self.finish_call(callee, argv, r.ret, r.throws);
        };
        // With one error type for all it goes where any error does, to a `catch` or out of a
        // function that throws. Glue has neither; a function that has neither either was found to
        // throw nothing (can_throw/), and says so with `VELT_CAN_THROW=why`.
        if self.cx.hir.types().one_error.is_some() {
            if self.leaves_to().is_some() || self.in_try() {
                return self.finish_call(callee, argv, r.ret, r.throws);
            }
            self.say_lost(&self.cx.fn_def(r.def).name);
        }
        if self.type_error_def().is_some_and(|(_, te)| te == e) {
            return self.panic_on_error(callee, argv, r, e);
        }
        self.push_scope(ScopeKind::Uncaught);
        let v = self.finish_call(callee, argv, r.ret, r.throws);
        self.scopes.pop();
        v
    }

    /// [`finish_ready_call`](Self::finish_ready_call) of a method that throws only std's
    /// `TypeError` (`e`: an array method's on a proxy, std/lang/proxy/array.velt): its error
    /// panics with `TypeError: <message>`, as std did before such a call site routed it
    /// (proxy_member_call.rs). An uncaught report here would put the report's code (the exit
    /// through the scheduler) into every program that converts a proxy to `any`.
    fn panic_on_error(
        &mut self,
        callee: Callee,
        argv: Vec<Operand>,
        r: &Ready,
        e: TyId,
    ) -> Operand {
        let vt = self.cx.ty(e);
        let caught = self.new_local(vt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: e,
        });
        let v = self.finish_call(callee, argv, r.ret, r.throws);
        self.scopes.pop();
        let next = self.new_block();
        if !self.dead() {
            self.goto(next);
        }
        self.switch_to(handler);
        // `TypeError: ` and its `message`, `Error`'s first field (entry.rs `error_root`).
        let (_, buf) = self.new_strbuf(0);
        self.push_text(&buf, "TypeError: ");
        let message = self.field_place(&Place::local(caught), e, 0);
        let ma = self.addr(message);
        self.push_str(&buf, ma);
        let text = self.temp(Ty::Agg(STR_AGG));
        let tp = self.addr(Place::local(text));
        self.strbuf_finish_at(buf, tp.clone());
        self.panic_call(tp);
        self.switch_to(next);
        v
    }

    /// The `Proxy` class type and its method `name`, ready to call, when this body routes the
    /// errors of an operation on `any` that runs `name` on a proxy and that method throws, or
    /// (`[PROXY_SET]`) when a `catch` of this function takes the `TypeError` of a `set` trap
    /// answering `false` ([`proxy_set_direct`](Self::proxy_set_direct), #3917).
    pub(super) fn proxy_route(&mut self, name: &str) -> Option<(TyId, Ready)> {
        if !self.proxy_routes || self.dead() {
            return None;
        }
        let (pty, r) = self.proxy_method_ready(name)?;
        // (A write may be refused without a trap.)
        if (r.throws.is_none() || !self.cx.proxy_traps())
            && !(name == velt_common::std_key!(proxy_set) && self.routes_refusal())
        {
            return None;
        }
        Some((pty, r))
    }

    /// [`proxy_route`](Self::proxy_route) of an operation on an `any`. Most programs only have views,
    /// which no `any` holds: a test before each of those was one for nothing.
    pub(super) fn any_proxy_route(&mut self, name: &str) -> Option<(TyId, Ready)> {
        let route = self.proxy_route(name)?;
        let (held, throws) = self.cx.any_proxies();
        let refuses = held && name == velt_common::std_key!(proxy_set);
        (throws || refuses && self.routes_refusal()).then_some(route)
    }

    /// Does the `TypeError` of a write a proxy's trap refuses reach a `catch` here, of this
    /// function or, leaving it, of a caller?
    pub(super) fn routes_refusal(&mut self) -> bool {
        let saved = std::mem::replace(&mut self.refusing, true);
        let routes = self.routes_type_error();
        self.refusing = saved;
        routes
    }

    /// The `Proxy` class type and its method `name`, ready to call, when the program has them.
    pub(super) fn proxy_method_ready(&mut self, name: &str) -> Option<(TyId, Ready)> {
        let pty = self.cx.prelude_proxy_ty()?;
        Some((pty, self.method_ready(pty, name)?))
    }

    /// The method `name` of the class type `ty`, ready to call directly (also when it throws).
    pub(super) fn method_ready(&mut self, ty: TyId, name: &str) -> Option<Ready> {
        let (d, _) = self.plain_adt(ty)?;
        let m = (self.dyn_members_of(d).into_iter())
            .find(|m| m.name == name && m.kind == DynMemberKind::Method)?;
        self.ready_with(ty, &m, true)
    }

    /// Before the slot call of an operation on the `any` (`data`, `desc`) that runs the `Proxy`
    /// method `name` on a proxy: when this body routes that method's errors (module docs), a
    /// branch to `direct` (given the `Proxy` object and its type) for a proxy, which joins the
    /// block returned (with what `direct` gave); the slot call follows in the other branch.
    /// `None`: no branch.
    pub(super) fn proxy_branch<R>(
        &mut self,
        name: &str,
        data: &Operand,
        desc: &Operand,
        direct: impl FnOnce(&mut Self, vir::Local, TyId, &Ready) -> R,
    ) -> Option<(vir::BlockId, R)> {
        let (pty, r) = self.any_proxy_route(name)?;
        let imp = self.cx.hir.any_impl()?;
        let table = self.vtable_addr(VtableKey::Impl(imp, pty));
        let is_proxy = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), table));
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is_proxy, yes, no);
        self.switch_to(yes);
        let obj = self.copy_to_temp(data.clone(), Ty::Ptr);
        let v = direct(self, obj, pty, &r);
        self.goto(done);
        self.switch_to(no);
        Some((done, v))
    }

    /// After the slot call: the join of [`proxy_branch`](Self::proxy_branch)'s branches.
    pub(super) fn proxy_join<R>(&mut self, done: Option<(vir::BlockId, R)>) {
        if let Some((done, _)) = done {
            self.goto(done);
            self.switch_to(done);
        }
    }

    /// Call the `Proxy` method `r` on the `Proxy` object `obj` (of type `pty`) with the owned
    /// `args`, as a call of a throwing function: an error goes to the innermost handler, after
    /// the arguments the method borrows are dropped. Its result, owned.
    pub(super) fn proxy_direct_call(
        &mut self,
        r: &Ready,
        obj: vir::Local,
        pty: TyId,
        args: Vec<(Place, TyId)>,
    ) -> Operand {
        let modes = self.cx.passed_modes(r.def);
        // The instance the slots' glue calls (`invoke_ready`), which reports no place of its own:
        // the one with its line in std is the trap's read compiled a second time.
        let fid = match self.cx.tracks_caller(r.def) {
            true => self.cx.func(super::Work::Tracked(
                r.def,
                r.targs.clone(),
                super::srcloc::UNKNOWN_LOC,
            )),
            false => self.cx.func_for(r.def, r.targs.clone()),
        };
        let this = self.any_this(obj, pty);
        // The borrowed arguments are dropped when this scope ends, also on the error's way out.
        self.push_scope(ScopeKind::Block);
        let mut argv = vec![this];
        for ((p, t), mode) in args.into_iter().zip(modes.into_iter().skip(1)) {
            let owned = mode == hir::PassMode::Owned;
            match self.cx.ty(t) {
                Ty::Unit => {}
                Ty::Agg(_) => argv.push(self.addr(p.clone())),
                _ => argv.push(Operand::Copy(p.clone())),
            }
            if !owned {
                self.own_place(p, t);
            }
        }
        let v =
            self.trap_error_reported(|lw| lw.finish_call(Callee::Func(fid), argv, r.ret, r.throws));
        if let Operand::Copy(p) = &v {
            self.take_temp(&p.clone());
        }
        self.pop_scope();
        v
    }

    /// `[PROXY_GET](key, receiver)` on the proxy `obj`: its result into the `any` at address `out`.
    pub(super) fn proxy_get_direct(
        &mut self,
        (obj, pty, r): (vir::Local, TyId, &Ready),
        key: ProxyKey,
        out: Operand,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let k = self.proxy_key(key);
        let recv = self.proxy_receiver(obj, pty);
        let v = self.proxy_direct_call(r, obj, pty, vec![(k, any), (recv, any)]);
        let op = self.operand_place(out, Ty::Ptr);
        let outp = proj(&op, Proj::Deref(avt));
        self.any_box_with(v, r.ret, &outp, true);
    }

    /// `[PROXY_SET](key, *value, receiver)` on the proxy `obj` (`value`: the address of an owned
    /// `any`); a trap answering `false` is Node's `TypeError` (module code is strict), thrown to
    /// a `catch` of this function that takes it or out of a function that throws it, else a stop.
    pub(super) fn proxy_set_direct(
        &mut self,
        (obj, pty, r): (vir::Local, TyId, &Ready),
        key: ProxyKey,
        value: Operand,
    ) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let k = self.proxy_key(key);
        let vp = self.operand_place(value, Ty::Ptr);
        let val = Place::local(self.copy_to_temp(Operand::Copy(proj(&vp, Proj::Deref(avt))), avt));
        let recv = self.proxy_receiver(obj, pty);
        let v = self.proxy_direct_call(r, obj, pty, vec![(k, any), (val, any), (recv, any)]);
        let ok = self.ready_bool(v, r.ret);
        let (good, bad) = (self.new_block(), self.new_block());
        self.branch(ok, good, bad);
        self.switch_to(bad);
        // The key's string for the message (a number key formatted only on this path).
        let ka = match key {
            ProxyKey::Str(k) => Operand::Copy(Place::local(k)),
            ProxyKey::Sym(_) => self.proxy_key_addr("Symbol()"),
            ProxyKey::Num(n) => {
                let s = self.temp(Ty::Agg(STR_AGG));
                let sa = self.addr(Place::local(s));
                let iv = Operand::Copy(Place::local(n));
                self.float_text_into(iv, Place::local(s));
                sa
            }
        };
        self.proxy_set_refused(obj, pty, &ka);
        self.switch_to(good);
    }

    /// Node's `TypeError` for a write of the key at address `key` that the proxy `obj` refused, as
    /// [`Self::proxy_set_direct`] throws it. In a program that freezes objects or has a key with
    /// only a getter, std tells whether a trap or the target refused it. Ends the block.
    pub(super) fn proxy_set_refused(&mut self, obj: vir::Local, pty: TyId, key: &Operand) {
        let saved = std::mem::replace(&mut self.refusing, true);
        let hook = velt_common::std_hook!(proxy_set_refused);
        if self.cx.write_refusals() && self.cx.std_hook_callable(hook) {
            let any = self.cx.any_ty();
            let p = self.proxy_receiver(obj, pty);
            let k = self.copy_to_temp(key.clone(), Ty::Ptr);
            let k = self.proxy_key(ProxyKey::Str(k));
            let msg = self.temp(Ty::Agg(STR_AGG));
            let (pa, ka) = (self.addr(p.clone()), self.addr(k.clone()));
            hooks::proxy_set_refused(self, ty::Any::arg(pa), ty::Any::arg(ka))
                .emit_to(self, Place::local(msg));
            self.drop_glue(p, any);
            self.drop_glue(k, any);
            let text = self.addr(Place::local(msg));
            if !self.throw_type_error_key("", (&text, Some(msg)), "") {
                self.type_error_key_fault("", &text, "");
            }
        } else {
            let msg = "'set' on proxy: trap returned falsish for property '";
            if !self.throw_type_error_key(msg, (key, None), "'") {
                self.panic_with_key(&format!("TypeError: {msg}"), key, "'");
                self.terminate(Terminator::Unreachable);
            }
        }
        self.refusing = saved;
    }

    /// `[PROXY_HAS](key)` on the proxy `obj` (`key`: the address of the key's string).
    pub(super) fn proxy_has_direct(
        &mut self,
        (obj, pty, r): (vir::Local, TyId, &Ready),
        key: Operand,
    ) -> Operand {
        let any = self.cx.any_ty();
        let kl = self.copy_to_temp(key, Ty::Ptr);
        let k = self.proxy_key(ProxyKey::Str(kl));
        let v = self.proxy_direct_call(r, obj, pty, vec![(k, any)]);
        self.ready_bool(v, r.ret)
    }

    /// `[PROXY_KEYS]()` on the proxy `obj`: its `string[]`, owned.
    pub(super) fn proxy_keys_direct(
        &mut self,
        (obj, pty, r): (vir::Local, TyId, &Ready),
    ) -> Operand {
        self.proxy_direct_call(r, obj, pty, vec![])
    }

    /// A `Proxy` method's `boolean` result `v` (of type `ret`) as a `Bool` operand.
    fn ready_bool(&mut self, v: Operand, ret: TyId) -> Operand {
        if self.cx.ty(ret) != Ty::Bool {
            ice("a `Proxy` method answering a boolean");
        }
        self.rvalue_temp(Ty::Bool, Rvalue::Use(v))
    }
}
