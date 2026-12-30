//! `++` and `--` (the other assignments are assign.rs's).

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::Rmw;
use super::assign::AssignTarget;
use super::dynamic_arith::DynRmw;
use crate::body::{FnCx, Want};
use crate::hir::{self, BinOp, ExprKind as H};

impl FnCx<'_, '_> {
    /// `++x` / `x--`. `as_value`: the result is used (needs the Block encoding).
    pub(crate) fn update(
        &mut self,
        op: ast::UpdateOp,
        prefix: bool,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        self.note_target_use(target);
        if let Some(h) = self.class_accessor_update(op, target, as_value && !prefix, as_value, span)
        {
            return h;
        }
        if let Some(h) = self.trusted_update(op, prefix, target, as_value, span) {
            return h;
        }
        let (h, temps) = self.with_asserted(true, span, |cx| {
            cx.target_scope(|cx| cx.update_here(op, prefix, target, as_value, span))
        });
        self.enum_changed(true, target);
        self.with_lets(temps, h)
    }

    fn update_here(
        &mut self,
        op: ast::UpdateOp,
        prefix: bool,
        target: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.never_receiver_write(target, None, span) {
            return h;
        }
        if let Some(h) = self.keyed_update(op, prefix, target, as_value, span) {
            return h;
        }
        let w = super::iface_nested::NestedWrite::Update(op, prefix);
        if let Some((h, _)) = self.iface_nested_write(target, w, as_value, span) {
            return h;
        }
        let place = match self.assign_target(target, span) {
            // `e!++` on a target that may be nullish reads it as `e!` (`asserted_rmw.rs`).
            Some(AssignTarget::Place(place)) if self.take_asserted(place.ty) => {
                let rmw = Rmw::Update(op, prefix);
                return self.asserted_place_rmw(place, rmw, as_value, span);
            }
            Some(AssignTarget::Place(p)) if as_value && prefix && self.int_update(&p) => {
                return self.element_update_value(op, target, span);
            }
            Some(AssignTarget::Place(place)) => place,
            Some(AssignTarget::Setter(obj)) => {
                return self.setter_update(obj, op, prefix, target, as_value, span)
            }
            Some(AssignTarget::Record(obj)) => {
                let rmw = Rmw::Update(op, prefix);
                return match self.asserted_record_rmw(obj, target, rmw, as_value, span) {
                    Ok(h) => h,
                    Err(obj) => {
                        let rmw = DynRmw::Update(op, prefix);
                        match self.any_record_rmw(obj, target, rmw, as_value, span) {
                            Ok(h) => h,
                            Err(obj) => self.record_update(obj, op, target, as_value, span),
                        }
                    }
                };
            }
            Some(AssignTarget::Indexer(obj)) => {
                return self.indexer_update(obj, op, prefix, target, as_value, span)
            }
            Some(AssignTarget::Dynamic(obj, _)) => {
                let rmw = DynRmw::Update(op, prefix);
                return self.dynamic_member_rmw(obj, target, rmw, as_value, span);
            }
            Some(AssignTarget::Keyed(obj, _)) => return self.index_error(&obj, span),
            None => return self.error_expr(span),
        };
        if self.cx.dynamic(place.ty) == Some(crate::any::Dynamic::Any) {
            return self.dynamic_place_rmw(place, DynRmw::Update(op, prefix), as_value, span);
        }
        if let Some(h) = self.narrowed_update(&place, (op, prefix), target, as_value, span) {
            return h;
        }
        let place = match self.place_update_operator(place, op, prefix, as_value, span) {
            Ok(h) => return h,
            Err(place) => place,
        };
        let lty = place.ty;
        self.literal_use_arith(&place);
        let opname = if op == ast::UpdateOp::Inc { "++" } else { "--" };
        // `w++` on an `f16`/`bf16`: `w += 1`, computed in f64 and rounded once (#2049).
        if self.cx.ty.is_storage_float(lty) {
            let f64_ = self.cx.ty.f64;
            let one = self.mk(H::Lit(hir::Lit::Float(1.0)), f64_, span);
            let bop = if op == ast::UpdateOp::Inc {
                ast::BinaryOp::Add
            } else {
                ast::BinaryOp::Sub
            };
            let mut stmts = Vec::new();
            if as_value {
                // As in JS: `++w` is the f64 result, `w++` the old value; the place stores the
                // result rounded (`Float16Array`'s `++e[0]` is `e[0] + 1`, unrounded).
                return self.storage_update_value(place, bop, prefix, span);
            }
            let Some(ca) = self.storage_rmw(place, bop, one, &mut stmts, span) else {
                return self.error_expr(span);
            };
            return self.with_temps(stmts, ca);
        }
        if !self.cx.ty.is_numeric(lty) {
            let Some(tn) = (!self.cx.ty.is_bottom(lty)).then(|| self.cx.display(lty)) else {
                return self.bottom_place(&place, span);
            };
            self.cx
                .err(format!("cannot apply `{opname}` to type `{tn}`"), span);
            return self.error_expr(span);
        }
        let one = if self.cx.ty.is_float(lty) {
            hir::Lit::Float(1.0)
        } else {
            hir::Lit::Int(velt_common::U128::new(1))
        };
        let one = self.mk(H::Lit(one), lty, span);
        let bop = if op == ast::UpdateOp::Inc {
            BinOp::Add
        } else {
            BinOp::Sub
        };
        let unit = self.cx.ty.unit;
        // `f().n++`, and `xs[f()]++` as a value (read, then updated): evaluated once.
        let mut place = place;
        let mut stmts = Vec::new();
        if as_value || Self::has_value_object(&place) {
            self.hoist_indices(&mut place, &mut stmts);
        }
        let read = self.place_read(&place, Want::Borrow);
        let ca = self.mk(
            H::CompoundAssign {
                op: bop,
                place: Box::new(place),
                value: Box::new(one),
            },
            unit,
            span,
        );
        if !as_value {
            return self.with_temps(stmts, ca);
        }
        let value = self.update_value(ca, read, prefix, span);
        self.with_temps_value(stmts, value)
    }
}
