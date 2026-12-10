//! The construct an expression is, by its operator and its operands' types.

use velt_common::std_hooks::{Construct, ConstructSet};

use crate::hir::{self, TyKind};

/// [`Construct::PowFloat`] if `e` is `**` (or `**=`) on floats, [`Construct::PowInt`] if it is
/// on integers, else nothing.
pub(in super::super) fn pow_bit(ty: &crate::types::Types, e: &hir::ExprKind) -> ConstructSet {
    use hir::{BinOp::Pow, ExprKind as E};
    let (E::Binary {
        op: Pow, lhs: x, ..
    }
    | E::CompoundAssign {
        op: Pow, place: x, ..
    }) = e
    else {
        return 0;
    };
    match ty.kind(x.ty) {
        TyKind::Float(_) => Construct::PowFloat.bit(),
        _ if ty.is_int(x.ty) => Construct::PowInt.bit(),
        _ => 0,
    }
}

/// [`Construct::DeepEq`] if `e` is `==` or `!=` on operands that may be aggregates (anything but
/// a number, a boolean or a string; a type parameter may be one): a `Binary` that lowering
/// compares by content, or the `Intrinsic::Same` sema makes of `==` on other types (body/expr
/// `ops.rs`), whose parts lowering may compare by content too, under deep equality's cycle guard
/// where a value can hold itself (velt_vir `glue/eq_cycles.rs`). Else nothing.
pub(in super::super) fn eq_bit(ty: &crate::types::Types, e: &hir::ExprKind) -> ConstructSet {
    use hir::{BinOp, ExprKind as E};
    let operand = match e {
        E::Binary {
            op: BinOp::Eq | BinOp::NotEq,
            lhs,
            ..
        } => lhs.ty,
        E::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Same),
            args,
        } => match args.first() {
            Some(a) => a.ty,
            None => return 0,
        },
        _ => return 0,
    };
    match ty.kind(operand) {
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => 0,
        _ => Construct::DeepEq.bit(),
    }
}

/// [`Construct::StrOrder`] if `e` is `<`, `<=`, `>` or `>=` on operands that may be strings
/// (anything but a number or a boolean; a type parameter may be one), else nothing.
pub(in super::super) fn order_bit(ty: &crate::types::Types, e: &hir::ExprKind) -> ConstructSet {
    use hir::{BinOp, ExprKind as E};
    let E::Binary {
        op: BinOp::Lt | BinOp::LtEq | BinOp::Gt | BinOp::GtEq,
        lhs,
        ..
    } = e
    else {
        return 0;
    };
    match ty.kind(lhs.ty) {
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool => 0,
        _ => Construct::StrOrder.bit(),
    }
}
