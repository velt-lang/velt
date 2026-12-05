//! A typed proxy's field read or write whose trap's error the body routes (#4396): in a user
//! body, when the `Proxy` method behind it throws ([`FnLower::proxy_route`]), the cold arm of a
//! field read or write of a proxiable type calls `[PROXY_GET]` / `[PROXY_SET]` directly, as an
//! operation on `any` does (proxy_throws.rs), instead of the glue, which can return no error. The
//! trap's error then goes to the innermost `catch` or leaves the function, whose type velt_sema
//! grew with it (`proxy_field_src`). Elsewhere (no trap throws, the standard library, glue) the
//! glue runs as before, and a trap's error ends the process as uncaught.

use velt_sema::hir::TyId;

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
        Some(self.any_unbox(&res, any, fty))
    }

    /// Field `name` of the proxy `u` set to the owned value at `value` (of type `vty`) through
    /// its `set` trap, called directly. `false`: this body doesn't route the trap's errors
    /// (nothing done).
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
        if !self.trap_error_goes(r.throws) {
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

    /// Can a trap's error of type `err` (`None`: none) leave from here: to the innermost `try`
    /// whose error type takes it, or out of a function whose error type does? velt_sema grows
    /// both by the read's error where it counts the read as throwing; a read it does not (a
    /// place whose function type throws nothing) keeps the glue, where the error ends the
    /// process as uncaught (owner decision (c) on #1174, kept there by #4396).
    fn trap_error_goes(&mut self, err: Option<TyId>) -> bool {
        let Some(err) = err else {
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
