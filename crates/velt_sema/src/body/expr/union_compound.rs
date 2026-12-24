//! `x op= v`, `x++` and `--x` on a variable, or a field path, whose declared type is a union or
//! may be `null`, narrowed here to a type the operator takes (`x += "!"` after `typeof x ===
//! "string"` on a `number | string`, `n++` on a `number | null` that is a number): `x = x op v`,
//! with `x` read as what it is narrowed to and the result converted back to the declared type, as
//! TypeScript checks it.

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::binary;
use super::ops::hir_binop;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, LocalId};

impl FnCx<'_, '_> {
    /// `place op= value` when `place` (`target`) is narrowed here, else `None` (nothing checked
    /// yet). Logical operators are not handled here.
    pub(super) fn narrowed_compound(
        &mut self,
        place: &hir::Expr,
        op: ast::BinaryOp,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        hir_binop(op)?;
        let (token, cur) = self.narrowed_target(place, target)?;
        let lty = place.ty;
        // `n += v` of a `T | null` gives a `T`, of a union any member.
        let hint = (self
            .cx
            .union_def(self.cx.ty.core(lty).unwrap_or(lty))
            .is_none())
        .then_some(cur.ty);
        let sum = binary(op, target.clone(), value.clone(), span);
        let r = self.expr(&sum, hint, Want::Move);
        if self.cx.ty.is_bottom(r.ty) {
            return Some(r);
        }
        let r = self.coerce(r, lty);
        self.unnarrow_fields(target);
        if let H::Local(l, _) = place.kind {
            self.check_capture_assign(l, target.span);
            self.unnarrow(l);
        }
        self.narrow_to_assigned(token, lty, &r);
        let kind = H::Assign {
            place: Box::new(place.clone()),
            value: Box::new(self.held_rechecked(r)),
        };
        let unit = self.cx.ty.unit;
        Some(self.mk(kind, unit, span))
    }

    /// `target++` / `--target` (`place`) when it is narrowed here to a number, or an error where
    /// its type isn't known yet (`untyped_update`), else `None`.
    pub(super) fn narrowed_update(
        &mut self,
        place: &hir::Expr,
        (op, prefix): (ast::UpdateOp, bool),
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        if self.untyped_update(place, span) {
            return Some(self.error_expr(span));
        }
        let (_, old) = self.narrowed_target(place, target)?;
        if !self.cx.ty.is_numeric(old.ty) {
            return None;
        }
        let one = ast::Lit::Int {
            value: 1,
            suffix: None,
        };
        let one = synth(ast::ExprKind::Lit(one), span);
        let op = match op {
            ast::UpdateOp::Inc => ast::BinaryOp::Add,
            ast::UpdateOp::Dec => ast::BinaryOp::Sub,
        };
        let assign = self.narrowed_compound(place, op, target, &one, span)?;
        if !as_value || self.cx.ty.is_bottom(assign.ty) {
            return Some(assign);
        }
        let read = match prefix {
            true => self.expr(target, None, Want::Borrow),
            false => old,
        };
        Some(self.update_value(assign, read, prefix, span))
    }

    /// The narrowed variable or field path `target` (`place`, of a union type or one that may be
    /// nothing) and its value as what it is narrowed to; `None` when it is read as declared.
    fn narrowed_target(
        &mut self,
        place: &hir::Expr,
        target: &ast::Expr,
    ) -> Option<(LocalId, hir::Expr)> {
        let lty = place.ty;
        let unknown = self.cx.dynamic(lty) == Some(crate::any::Dynamic::Unknown);
        if !unknown && self.cx.ty.core(lty).is_none() && self.cx.union_def(lty).is_none() {
            return None;
        }
        let token = match place.kind {
            H::Local(l, _) => l,
            H::Field { .. } => self.existing_field_token(target)?,
            _ => return None,
        };
        let known = (self.f.scopes.iter()).any(|s| {
            s.narrowed.contains(&token)
                || s.members.iter().any(|(x, _)| *x == token)
                || unknown && s.classes.iter().any(|(x, _)| *x == token)
        });
        if !known {
            return None;
        }
        let cur = self.payload_expr(target, None, Want::Borrow);
        (cur.ty != lty && !self.cx.ty.is_bottom(cur.ty)).then_some((token, cur))
    }
}
