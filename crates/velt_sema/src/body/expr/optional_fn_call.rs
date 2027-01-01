//! Calling an optional member of function type after a check: `if (o.onError) o.onError(e)`,
//! `o.f ? o.f(x) : d`. The member reads as its function once a check narrowed the field path
//! (`field_narrow`; the read is checked again, so a call that cleared it in between panics
//! instead of calling `null`); without such a check the call is an error, as in TypeScript
//! ("cannot invoke an object which is possibly undefined"). A field of a union type with a
//! function member is called the same way once a `typeof` test narrowed it to that member
//! (`typeof p.f === "function" ? p.f() : p.f`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::method::Resolved;
use crate::body::returns::ret_of;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// `object.prop(args)` where `prop` is not a method of `recv` (the checked `object`) but an
    /// optional field holding a function, or a field of a union type with a function member (a
    /// `typeof` test narrowed it): the call of the function it holds, or `Err(recv)` when that
    /// is not the case.
    pub(super) fn optional_fn_member_call(
        &mut self,
        object: &ast::Expr,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.optional_fn_field(recv.ty, &prop.name, prop.span) {
            return Err(recv);
        }
        let r = self.in_place_receiver(object, recv);
        let h = self.member_of(r.recv, prop, Want::Borrow, span);
        let h = self.after_receiver(r.before, h);
        let span_h = h.span;
        let f = self.with_payload_at(span_h, |s| {
            s.narrowed_field(object, prop, h, Want::Borrow, None)
        });
        if self.cx.ty.opt_payload(f.ty).is_some() {
            let what = self.cx.ty.nothing_of(f.ty).map_or("null", |n| n.word());
            let callee = Span {
                hi: prop.span.hi,
                ..object.span
            };
            self.cx.error(
                Diagnostic::error(
                    format!("cannot call `{}`: it may be {what}", prop.name),
                    callee,
                )
                .with_note(format!(
                    "the field is optional: check it first (`if (x.{0}) x.{0}(…)`) or call it with `?.()`",
                    prop.name
                )),
            );
            self.check_args_loose(args);
            return Ok(self.error_expr(span));
        }
        if self.cx.union_def(f.ty).is_some() {
            let callee = Span {
                hi: prop.span.hi,
                ..object.span
            };
            let ty = self.cx.display(f.ty);
            self.cx.error(
                Diagnostic::error(format!("cannot call `{}` of type `{ty}`", prop.name), callee)
                    .with_note(format!(
                        "narrow it to its function first: `typeof x.{0} === \"function\" ? x.{0}(…) : …`",
                        prop.name
                    )),
            );
            self.check_args_loose(args);
            return Ok(self.error_expr(span));
        }
        Ok(self.call_value(f, args, span))
    }

    /// `recv.name(...)` where `recv` reads a `T | null` variable narrowed to its `T` and `name`
    /// is a helper of `T | null` that `T` lacks (`isNull`, `unwrap`, `unwrapOr`, `map`;
    /// `let x: string | null = "a"; x.unwrapOr("b")`): the variable itself, so the helper of
    /// its declared type is called (on a present value it gives the value, as the narrowing
    /// says). Other receivers are returned as they are.
    pub(super) fn nullable_helper_receiver(&mut self, recv: hir::Expr, name: &str) -> hir::Expr {
        if !matches!(name, "isNull" | "unwrap" | "unwrapOr" | "map") {
            return recv;
        }
        let H::UnwrapSome(base, _) = &recv.kind else {
            return recv;
        };
        if !matches!(base.kind, H::Local(..)) || self.member_named(recv.ty, name) {
            return recv;
        }
        let H::UnwrapSome(base, _) = recv.kind else {
            unreachable!("ICE: matched above")
        };
        *base
    }

    /// Does `t` have a method or a field `name`? A read-only array and a tuple have an array's
    /// methods, a union of arrays the methods they share, and a record of functions one of any name.
    fn member_named(&mut self, t: hir::TyId, name: &str) -> bool {
        if self.cx.dynamic(t).is_some() || matches!(self.cx.ty.kind(t), TyKind::Tuple(_)) {
            return true;
        }
        if let Some(members) = self.cx.union_members(t) {
            return members.into_iter().all(|m| self.member_named(m, name));
        }
        if let Some((_, v)) = self.record_args(t) {
            let v = self.cx.ty.core(v).unwrap_or(v);
            if self.callable_member(v) || self.cx.dynamic(v).is_some() {
                return true;
            }
        }
        let twin = self.cx.ty.mutable_twin(t);
        self.resolve_method(twin, name).is_some()
            || self.field_of(t, name).is_some()
            || self.iface_field_of(t, name).is_some()
            || self.cx.record_view_member(t, name).is_some()
    }

    /// Is field or getter `name` of type `t` (and not a method of it) an optional function value?
    fn optional_fn_field(&mut self, t: hir::TyId, name: &str, at: Span) -> bool {
        if self.cx.ty.opt_payload(t).is_some() {
            return false;
        }
        let getter = match self.resolve_method(t, name) {
            // TypeScript narrows what a getter gives as it narrows a field.
            Some(r) if self.is_getter(&r) => self.getter_gives(r, at),
            Some(_) => return false,
            None => None,
        };
        let field = match self.field_of(t, name) {
            _ if getter.is_some() => getter,
            Some((_, fty)) => Some(fty),
            // A field of an interface value (read through its slot), or a named member of a
            // type that is also a record.
            None => match self.iface_field_of(t, name) {
                Some(f) => Some(f.ty),
                None => self.cx.record_view_member(t, name),
            },
        };
        let Some(fty) = field else {
            return false;
        };
        let p = self.present_payload(fty).unwrap_or(fty);
        // A union with a function member (`string | (() => string)`), optional or not: callable
        // once a `typeof` test narrowed the field to that member.
        if let Some(members) = self.cx.union_members(p) {
            return members.iter().any(|m| self.callable_member(*m));
        }
        if self.cx.ty.opt_payload(fty).is_none() {
            return false;
        }
        // A generic function too: an optional generic method (`wrapAction?<A>(a: A): A`) is
        // such a field.
        matches!(self.cx.ty.kind(p), TyKind::FnPtr { .. })
            || self.cx.generic_sig(p).is_some()
            || self.cx.is_overload_set(p)
            || matches!(
                self.cx.dynamic(p),
                Some(crate::any::Dynamic::Function | crate::any::Dynamic::Any)
            )
    }

    /// The type a read of getter `r` gives, at `at`.
    fn getter_gives(&mut self, r: Resolved, at: Span) -> Option<hir::TyId> {
        let (ret, args) = match r {
            Resolved::Def { def, slots, .. } | Resolved::Virtual { def, slots, .. } => {
                let args: Option<Vec<hir::TyId>> = slots.into_iter().collect();
                (ret_of(self.cx, def, at), args?)
            }
            Resolved::Iface {
                method, iface_args, ..
            } => (method.ret, iface_args),
            Resolved::Builtin(_) => return None,
        };
        Some(self.cx.subst(ret, &args))
    }

    fn callable_member(&self, m: hir::TyId) -> bool {
        matches!(self.cx.ty.kind(m), TyKind::FnPtr { .. }) || self.cx.is_overload_set(m)
    }
}
