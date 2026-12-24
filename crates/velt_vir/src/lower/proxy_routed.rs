//! A typed proxy's field read or write whose trap's error the body routes (#4396): in a user
//! body, when the `Proxy` method behind it throws ([`FnLower::proxy_route`]), the cold arm of a
//! field read or write of a proxiable type calls `[PROXY_GET]` / `[PROXY_SET]` directly, as an
//! operation on `any` does (proxy_throws.rs), instead of the glue, which can return no error. The
//! trap's error then goes to the innermost `catch` or leaves the function, whose type velt_sema
//! grew with it (`proxy_field_src`). Elsewhere (no trap throws, the standard library, glue) the
//! glue runs as before, and a trap's error ends the process as uncaught.

use velt_sema::hir::{self, DefId, TyId};

use super::any_proxy::ProxyKey;
use super::{FnLower, ScopeKind};
use crate::vir::{Operand, Place, Ty};

impl FnLower<'_, '_> {
    /// Field `name` of the proxy `u` through its `get` trap, called directly: the field's value
    /// (owned) as an `fty`. `None`: this body doesn't route the trap's errors.
    pub(super) fn proxy_get_routed(
        &mut self,
        u: &Operand,
        name: &str,
        fty: TyId,
    ) -> Option<Operand> {
        let (pty, r) = self.proxy_route(velt_common::std_key!(proxy_get))?;
        if !self.trap_error_goes(r.throws) {
            return None;
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let obj = self.copy_to_temp(u.clone(), Ty::Ptr);
        let ka = self.proxy_key_addr(name);
        let key = self.copy_to_temp(ka, Ty::Ptr);
        let res = Place::local(self.temp(avt));
        let out = self.addr(res.clone());
        self.proxy_get_direct((obj, pty, &r), ProxyKey::Str(key), out);
        let u = Operand::Copy(Place::local(obj));
        Some(self.any_unbox_kept_if(&res, fty, |lw| lw.object_view_kept(&u)))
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
        if r.throws.is_some() && !self.trap_error_goes(r.throws) {
            return false;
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

    /// Can a trap's error of type `err` (`None`: none) leave from here: to the innermost `try`
    /// whose error type takes it, or out of a function whose error type does? velt_sema grows
    /// both by the read's error where it counts the read as throwing; a read it does not (a
    /// place whose function type throws nothing) keeps the glue, where the error ends the
    /// process as uncaught (owner decision (c) on #1174, kept there by #4396).
    /// Never in a program where velt_sema counted no such read (`Program::proxy_field_errors`:
    /// its proxies all have an empty handler, or it makes none).
    pub(super) fn trap_error_goes(&mut self, err: Option<TyId>) -> bool {
        let Some(err) = err.filter(|_| self.cx.hir.proxy_field_errors()) else {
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
            None => match self.throws {
                Some(t) => self.takes_error(t, err),
                None => false,
            },
        }
    }
}
