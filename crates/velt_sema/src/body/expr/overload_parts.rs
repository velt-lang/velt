//! Members, elements and method calls of an `any`, and what those of a result of an overloaded
//! function are (`overload_any`): each is an `any` that remembers the type the part has in the first
//! signature's result, as the result itself does.

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, TyId};

/// `v.name`.
fn member_of(v: ast::Expr, name: &str, span: Span) -> ast::ExprKind {
    ast::ExprKind::Member {
        object: Box::new(v),
        prop: ast::Ident {
            name: name.to_string(),
            span,
        },
        optional: false,
    }
}

impl FnCx<'_, '_> {
    /// `obj.name` / `obj["name"]` on an `any`: `Err(obj)` when `obj` is not dynamic.
    pub(crate) fn dynamic_get(
        &mut self,
        obj: hir::Expr,
        name: &str,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // What the class `Error` itself has is read from the error, with its own type.
        if want != Want::BorrowMut {
            if let Some(error) = self
                .error_tested(&obj)
                .filter(|e| self.error_has(e.ty, name))
            {
                return Err(error);
            }
        }
        let part = self.overload_part(&obj, span, |v| member_of(v, name, span));
        let generic = want != Want::BorrowMut && self.is_generic_instance(&obj);
        let h = self.dynamic_get_plain(obj, name, want, span)?;
        if generic {
            return Ok(self.generic_member(h, name));
        }
        Ok(self.as_overload_part(h, part))
    }

    /// `obj[index]` on an `any`: a string key reads the member it names, a number key the
    /// element, an `any` key either by its `typeof` at run time.
    pub(crate) fn dynamic_index(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let part = self.overload_part(&obj, span, |v| ast::ExprKind::Index {
            object: Box::new(v),
            index: Box::new(index.clone()),
            more: vec![],
            optional: false,
        });
        let h = self.dynamic_index_plain(obj, index, want, span)?;
        Ok(self.as_overload_part(h, part))
    }

    /// The `any` element `k` of a value of type `t` is, read at `span`, where `t` is that of an
    /// overloaded function's result ([`Self::overload_part`]).
    pub(crate) fn overload_elem(&mut self, t: TyId, k: usize, span: Span) -> Option<TyId> {
        self.cx.ty.overload_first(t)?;
        let index = synth(
            ast::ExprKind::Lit(ast::Lit::Int {
                value: velt_common::U128::new(k as u128),
                suffix: None,
            }),
            span,
        );
        let mut whole = self.error_expr(span);
        whole.ty = t;
        let part = self.overload_part(&whole, span, |v| ast::ExprKind::Index {
            object: Box::new(v),
            index: Box::new(index),
            more: vec![],
            optional: false,
        })?;
        let any = self.any_ty()?;
        Some(self.any_or_first(any, part))
    }

    /// `recv.name(args)` on an `any`: `Err(recv)` when `recv` is not dynamic.
    pub(crate) fn dynamic_method_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // A string enum's value has the methods of a string.
        let recv = match self.is_string_enum(recv.ty) {
            true => self.widen_literal_receiver(recv, &prop.name),
            false => recv,
        };
        let part = self.overload_part(&recv, span, |v| ast::ExprKind::Call {
            callee: Box::new(synth(member_of(v, &prop.name, prop.span), prop.span)),
            type_args: vec![],
            args: args.to_vec(),
            optional: false,
        });
        self.note_object_method(&recv, &prop.name, args);
        let h = self.dynamic_method_call_plain(recv, prop, args, span)?;
        Ok(self.as_overload_part(h, part))
    }

    /// The type of a part of `whole` (`part` of a name for it: a member, an element, what a method
    /// gives), when that is the result of an overloaded function's call: what it is of the first
    /// signature's.
    pub(super) fn overload_part(
        &mut self,
        whole: &hir::Expr,
        span: Span,
        part: impl FnOnce(ast::Expr) -> ast::ExprKind,
    ) -> Option<TyId> {
        let t = self.cx.ty.overload_first(whole.ty)?;
        self.note_overload_value(span);
        let name = ast::Ident {
            name: "<whole>".into(),
            span: whole.span,
        };
        let held = synth(ast::ExprKind::Ident(name.clone()), whole.span);
        let part = synth(part(held), span);
        self.remembered_trial(&part, t, |s| {
            s.push_scope();
            s.declare_local(&name, t, LocalKind::Const);
            let ty = s.expr(&part, None, Want::Borrow).ty;
            s.pop_scope();
            ty
        })
    }

    /// The `any` `h` as one that remembers `part` ([`Self::overload_part`]).
    pub(super) fn as_overload_part(&mut self, mut h: hir::Expr, part: Option<TyId>) -> hir::Expr {
        if let Some(t) = part.filter(|_| self.is_plain_any(h.ty)) {
            h.ty = self.any_or_first(h.ty, t);
        }
        h
    }

    fn is_plain_any(&self, t: TyId) -> bool {
        self.is_any(t) && !self.cx.ty.any_fallbacks.contains_key(&t)
    }
}
