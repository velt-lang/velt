//! A typed proxy's field read or write whose trap's error the body routes (#4396): in a user
//! body, when the `Proxy` method behind it throws ([`FnLower::proxy_route`]), the cold arm of a
//! field read or write of a proxiable type calls `[PROXY_SET]` directly, as an
//! operation on `any` does (proxy_throws.rs), or `[PROXY_GET]` through glue that gives back its
//! error (`Glue::ProxyGetTry`; a write too with one error type for all, `Glue::ProxySetTry`), instead
//! of the glue that can return no error. The
//! trap's error then goes to the innermost `catch` or leaves the function, whose type velt_sema
//! grew with it (`proxy_field_src`). Elsewhere (no trap throws, the standard library, glue) the
//! glue runs as before, and a trap's error ends the process as uncaught.

use velt_sema::hir::{self, DefId, TyId};

use super::any_proxy::ProxyKey;
use super::frozen_mark::UncaughtVia;
use super::{FnLower, Glue, ScopeKind, Work};
use crate::vir::{self, Callee, Operand, Place, Rvalue, Terminator, Ty};

fn cbool(b: bool) -> Operand {
    Operand::Const(vir::Const::Bool(b), Ty::Bool)
}

impl FnLower<'_, '_> {
    /// Which errors of what `f` does with an `any` or a proxy its body routes: hands to a `catch`
    /// or on to its caller, where others end the program.
    pub(super) fn set_routes(&mut self, f: &hir::FnDef) {
        let in_module = |ms: &[&str]| {
            ms.iter().any(|m| {
                f.name
                    .strip_prefix(m)
                    .is_some_and(|rest| rest.starts_with("::"))
            })
        };
        // With one error type for all, std's functions hand on what an `any` they ask throws too
        // (can_throw/ finds which do).
        let all = self.cx.hir.types().one_error.is_some();
        self.proxy_routes = self.user_body
            || in_module(&velt_common::std_modules::PROXY_MODULES)
            || all && self.cx.trap_errors();
        self.any_call_routes =
            self.user_body || all || velt_common::std_modules::calls_any_for_caller(&f.name);
        self.cast_routes = in_module(&velt_common::std_modules::CAST_CATCH_MODULES);
    }

    /// Field `name` of the proxy `u` through its `get` trap, whose error this body routes: the
    /// field's value (owned), an `fty`, into `dest`. `false`: this body doesn't route the trap's
    /// errors (nothing done).
    ///
    /// The call of the trap and the check of its answer are out of line, one function per field
    /// type (`Glue::ProxyGetTry`): written out they are some 200 lines of VIR, at every read of a
    /// field in a program with a trap that throws. A `catch` that takes the `TypeError` of an
    /// answer that is no `fty` too has the read written out: only the site can throw to it.
    pub(super) fn proxy_get_routed(
        &mut self,
        u: &Operand,
        name: &str,
        fty: TyId,
        dest: &Place,
    ) -> bool {
        let Some((pty, r)) = self.proxy_route(velt_common::std_key!(proxy_get)) else {
            return false;
        };
        let Some(e) = r.throws else {
            return false;
        };
        if !self.trap_error_goes(r.throws) {
            return false;
        }
        let ka = self.proxy_key_addr(name);
        if !self.routes_type_error() {
            let out = self.addr(dest.clone());
            if self.proxy_get_try(e, [u.clone(), ka.clone(), out], fty) {
                return true;
            }
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let obj = self.copy_to_temp(u.clone(), Ty::Ptr);
        let key = self.copy_to_temp(ka, Ty::Ptr);
        let res = Place::local(self.temp(avt));
        let out = self.addr(res.clone());
        self.proxy_get_direct((obj, pty, &r), ProxyKey::Str(key), out);
        let u = Operand::Copy(Place::local(obj));
        let v = self.any_unbox_kept_if(&res, fty, |lw| lw.object_view_kept(&u));
        if !self.dead() {
            self.assign(dest.clone(), Rvalue::Use(v));
        }
        true
    }

    /// A read through the `get` trap of the proxy `args[0]`, of the key whose string is at
    /// `args[1]`, into the `fty` at `args[2]`: a call of `Glue::ProxyGetTry`, and the way on of
    /// the trap's error of type `e`. `false`, with nothing emitted: the error has no value.
    pub(super) fn proxy_get_try(&mut self, e: TyId, args: [Operand; 3], fty: TyId) -> bool {
        self.proxy_try(Glue::ProxyGetTry, e, args, fty)
    }

    /// The call of `glue` (`Glue::ProxyGetTry` or `Glue::ProxySetTry`) for the field type `fty`, as
    /// [`Self::proxy_get_try`] says.
    fn proxy_try(&mut self, glue: Glue, e: TyId, args: [Operand; 3], fty: TyId) -> bool {
        let evt = self.cx.ty(e);
        if evt == Ty::Unit {
            return false;
        }
        let err = Place::local(self.temp(evt));
        let ea = self.addr(err.clone());
        let f = self.cx.func(Work::Glue(glue, fty));
        let ok = Place::local(self.temp(Ty::Bool));
        let args = args.into_iter().chain([ea]).collect();
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        let (good, threw) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(ok), good, threw);
        self.switch_to(threw);
        self.fill_throw_loc();
        self.trap_error_reported(|lw| lw.route_error(Operand::Copy(err), e));
        self.switch_to(good);
        true
    }

    /// `f`, which sends a trap's error on: one nothing takes is reported by a call
    /// (`Glue::Uncaught`), as every read through a proxy may end there.
    pub(super) fn trap_error_reported<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let via = match self.uncaught_glue {
            UncaughtVia::Inline => UncaughtVia::Glue,
            v => v,
        };
        let outer = std::mem::replace(&mut self.uncaught_glue, via);
        let v = f(self);
        self.uncaught_glue = outer;
        v
    }

    /// `Glue::ProxyGetTry` of the field type `fty`: `(proxy, key: *string, out: *F, err: *E)`,
    /// the `get` trap's answer for `key` checked as an `F` into `*out`, or `false` with the error
    /// the trap threw at `*err`. An answer that is no `F` stops the program, as in
    /// `Glue::ProxyGet`.
    pub(super) fn proxy_get_try_glue(&mut self, [data, key, out, err]: [vir::Local; 4], fty: TyId) {
        let name = velt_common::std_key!(proxy_get);
        let ready = self.proxy_method_ready(name);
        let Some((pty, r, e)) = ready.and_then(|(p, r)| r.throws.map(|e| (p, r, e))) else {
            super::ice("a routed read of a proxy whose `get` throws nothing")
        };
        let evt = self.cx.ty(e);
        let caught = self.new_local(evt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: e,
        });
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let res = Place::local(self.temp(avt));
        let ra = self.addr(res.clone());
        self.proxy_get_direct((data, pty, &r), ProxyKey::Str(key), ra);
        self.scopes.pop();
        self.push_scope(ScopeKind::Block);
        let v = match fty == any {
            true => Operand::Copy(res),
            false => {
                let u = Operand::Copy(Place::local(data));
                self.any_unbox_kept_if(&res, fty, |lw| lw.object_view_kept(&u))
            }
        };
        let to = self.deref_param(out, fty);
        self.store(to, v);
        self.scopes.pop();
        self.terminate(Terminator::Return(cbool(true)));
        self.switch_to(handler);
        let to = self.deref_param(err, e);
        self.store(to, Operand::Copy(Place::local(caught)));
        self.terminate(Terminator::Return(cbool(false)));
    }

    /// `Glue::ProxySetTry` of the field type `fty`: `(proxy, key: *string, v: *F, err: *E) -> bool`
    /// (owns `*v`), the `set` trap, or `false` with what it threw, or the `TypeError` of a write it
    /// refused, at `*err`.
    pub(super) fn proxy_set_try_glue(&mut self, [data, key, v, err]: [vir::Local; 4], fty: TyId) {
        let name = velt_common::std_key!(proxy_set);
        let ready = self.proxy_method_ready(name);
        let Some((pty, r, e)) = ready.and_then(|(p, r)| r.throws.map(|e| (p, r, e))) else {
            super::ice("a routed write of a proxy whose `set` throws nothing")
        };
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        // Some values become an `any` through temporaries of their own, dropped on both ways out.
        let depth = self.scopes.len();
        self.push_scope(ScopeKind::Block);
        let val = self.deref_param(v, fty);
        let boxed = Place::local(self.temp(avt));
        self.any_box_into(Operand::Copy(val), fty, &boxed);
        let vp = self.addr(boxed);
        let evt = self.cx.ty(e);
        let caught = self.new_local(evt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: e,
        });
        // The refusal's `TypeError` goes to that handler too.
        self.cast_routes = true;
        self.proxy_set_direct((data, pty, &r), ProxyKey::Str(key), vp);
        self.scopes.pop();
        if !self.dead() {
            self.emit_drops_from(depth);
            self.terminate(Terminator::Return(cbool(true)));
        }
        self.switch_to(handler);
        let to = self.deref_param(err, e);
        self.store(to, Operand::Copy(Place::local(caught)));
        self.pop_scope();
        self.terminate(Terminator::Return(cbool(false)));
    }

    /// Field `name` of the proxy `u` set to the owned value at `value` (of type `vty`) through
    /// its `set` trap, called directly. `false`: this body routes neither the trap's errors nor
    /// the `TypeError` of its answering `false` (nothing done).
    pub(super) fn proxy_set_routed(
        &mut self,
        u: &Operand,
        name: &str,
        value: &Place,
        vty: TyId,
    ) -> bool {
        let Some((pty, r)) = self.proxy_route(velt_common::std_key!(proxy_set)) else {
            return false;
        };
        // No trap's error: routed for the `TypeError` of a trap answering `false` alone.
        if r.throws.is_some() && !self.trap_error_goes(r.throws) && !self.refusal_goes() {
            return false;
        }
        // Out of line as a read is, one function per type of the value: written out, a write was the
        // largest part of a program's code whose `Map`s may be proxies. The `TypeError` of a refused
        // write is of the one error type too, so it goes where the trap's errors do.
        if let Some(e) = r.throws.filter(|_| self.cx.hir.types().one_error.is_some()) {
            let ka = self.proxy_key_addr(name);
            let vp = self.addr(value.clone());
            if self.proxy_try(Glue::ProxySetTry, e, [u.clone(), ka, vp], vty) {
                return true;
            }
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let obj = self.copy_to_temp(u.clone(), Ty::Ptr);
        let ka = self.proxy_key_addr(name);
        let key = self.copy_to_temp(ka, Ty::Ptr);
        let boxed = Place::local(self.temp(avt));
        self.any_box_into(Operand::Copy(value.clone()), vty, &boxed);
        let vp = self.addr(boxed);
        self.proxy_set_direct((obj, pty, &r), ProxyKey::Str(key), vp);
        true
    }

    /// A generic read of the field behind slot `slot` of interface `iface` (`x.name` with
    /// `T extends { name: string }`) on `recv`, of the proxiable `recv_ty` at this instance: read
    /// as `recv.name` is, so that the `get` trap's error is routed (the field's accessor, a
    /// function of its own, can't pass it on). `None`: not such a read, or this body doesn't
    /// route the trap's errors (the accessor is called).
    pub(super) fn param_field_routed(
        &mut self,
        (iface, slot): (DefId, u32),
        recv: &hir::Expr,
        (recv_ty, want): (TyId, TyId),
    ) -> Option<Operand> {
        if !self.cx.proxiable(recv_ty) {
            return None;
        }
        let (_, r) = self.proxy_route(velt_common::std_key!(proxy_get))?;
        if !self.trap_error_goes(r.throws) {
            return None;
        }
        let hir::Def::Interface(i) = self.cx.hir.def(iface) else {
            return None;
        };
        let name = i.methods.get(slot as usize)?.name.clone();
        let field = name.strip_prefix('<')?.strip_suffix('>')?;
        if field.starts_with("set ") {
            return None;
        }
        let index = self.field_named(recv_ty, field)?;
        if self.is_unit_field(recv_ty, index) {
            return None;
        }
        // An accessor that reads the field as it is, or as an option holding it (a required
        // field read through an optional one); one that converts it otherwise (a `string` as a
        // `string | number`) is called.
        let fty = self.cx.member_ty(recv_ty, index);
        let some = match self.cx.kind(want) {
            hir::TyKind::Option(p, _) if fty != want => p == fty,
            _ => false,
        };
        if fty != want && !some {
            return None;
        }
        let v = self.proxy_field_read(recv, recv_ty, index, hir::UseMode::Move);
        if !some || self.dead() {
            return Some(v);
        }
        Some(self.wrap_some_value(v, fty, want))
    }

    /// A generic write of the field behind setter slot `slot` of interface `iface` (`x.name = v`
    /// with `T extends { name: string }`, #4747): `args` the receiver and the value, on `recv`
    /// of the proxiable `recv_ty` at this instance. Written as `recv.name = v` is, so that the
    /// `set` trap's error is routed (the setter, a function of its own, can't pass it on).
    /// `None`: not such a write, or this body doesn't route the trap's errors (the setter is
    /// called).
    pub(super) fn param_field_write_routed(
        &mut self,
        (iface, slot): (DefId, u32),
        args: &[hir::Expr],
        recv_ty: TyId,
    ) -> Option<Operand> {
        if !self.cx.proxiable(recv_ty) {
            return None;
        }
        let (_, r) = self.proxy_route(velt_common::std_key!(proxy_set))?;
        if !self.trap_error_goes(r.throws) {
            return None;
        }
        let hir::Def::Interface(i) = self.cx.hir.def(iface) else {
            return None;
        };
        let name = i.methods.get(slot as usize)?.name.clone();
        let field = name.strip_prefix("<set ")?.strip_suffix('>')?;
        if field.ends_with("()") {
            return None;
        }
        let index = self.field_named(recv_ty, field)?;
        if self.is_unit_field(recv_ty, index) {
            return None;
        }
        let [recv, value] = args else {
            return None;
        };
        // A setter that converts the value (a `string` field written as `string | number`) is
        // called.
        let fty = self.cx.member_ty(recv_ty, index);
        if self.sub(value.ty) != fty {
            return None;
        }
        let place = hir::Expr {
            kind: hir::ExprKind::Field {
                base: Box::new(recv.clone()),
                index,
                mode: hir::UseMode::BorrowMut,
            },
            ty: value.ty,
            span: value.span,
        };
        Some(self.proxy_assign(&place, recv, index, value))
    }

    /// With one error type for all, `[PROXY_SET]` throws where a write is refused too, so that it
    /// throws says nothing of the program's traps: does the refusal reach a `catch` from here?
    pub(super) fn refusal_goes(&mut self) -> bool {
        self.cx.hir.types().one_error.is_some() && self.routes_refusal()
    }

    /// Can a trap's error of type `err` (`None`: none) leave from here: to the innermost `try`
    /// whose error type takes it, or out of a function whose error type does? velt_sema grows
    /// both by the read's error where it counts the read as throwing; a read it does not (a
    /// place whose function type throws nothing) keeps the glue, where the error ends the
    /// process as uncaught (owner decision (c) on #1174, kept there by #4396).
    /// Never in a program where velt_sema counted no such read (`Program::proxy_field_errors`:
    /// its proxies all have an empty handler, or it makes none).
    pub(super) fn trap_error_goes(&mut self, err: Option<TyId>) -> bool {
        let Some(err) = err.filter(|_| self.cx.trap_errors()) else {
            return false;
        };
        let handler = (self.scopes.iter().enumerate().rev())
            .filter(|(i, _)| !self.left_by_edge(*i))
            .find_map(|(_, s)| match s.kind {
                ScopeKind::Try { ty, .. } => Some(Some(ty)),
                ScopeKind::Uncaught => Some(None),
                _ => None,
            });
        match handler {
            Some(Some(ty)) => self.takes_error(ty, err),
            Some(None) => false,
            None => match self.counted_leaves(err) {
                Some(t) => self.takes_error(t, err),
                None => false,
            },
        }
    }

    /// The error type of this function, for a question about the operation lowered now. One that
    /// velt_sema didn't count as throwing (no trap of the program that it runs throws: `"a" in x`
    /// with a handler that has a `get` alone) asks in a function that throws nothing too; of one
    /// it did count, can_throw/ knows ([`own_error`](Self::own_error)). Std's code has no such
    /// place of its own: there it is the one that asked for the function first (`asked_from`).
    fn counted_leaves(&mut self, err: TyId) -> Option<TyId> {
        let site = self.cx.user_site;
        let counted = site != self.asked_from && self.cx.counted_throwing(site);
        match counted {
            true => self.own_error(Some(err)),
            false => {
                self.say_lost("what a proxy's trap throws");
                self.throws
            }
        }
    }
}
