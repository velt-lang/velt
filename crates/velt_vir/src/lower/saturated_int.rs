//! The standard library's integers converted to a small integer type: `xs.length as u8`. User
//! code has them as numbers, so the conversion saturates like that of any number.

use velt_sema::hir::{self, TyId};

use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Rvalue, Ty, UnOp};

impl FnLower<'_, '_> {
    /// `inner as to` for an integer made a number (`xs.length as u8`, whose length is a `usize`)
    /// and an integer type `to` of at most 32 bits: the integer brought into `to`'s range, which
    /// is what the number saturates to, without the way through `f64` (one beyond 2^53, which
    /// `f64` rounds, is out of range either way). `None` for anything else.
    pub(super) fn saturated_int(&mut self, inner: &hir::Expr, to: TyId) -> Option<Operand> {
        let hir::ExprKind::Cast(x) = &inner.kind else {
            return None;
        };
        let (from, vto) = (self.vty(x.ty), self.vty(to));
        let halves = self.half_of(x.ty).is_some() || self.half_of(to).is_some();
        if self.vty(inner.ty) != Ty::F64 || halves {
            return None;
        }
        let ((min, max), (least, most)) = (small_range(vto)?, int_range(from)?);
        let v = self.expr(x);
        let v = self.operand_place(v, from);
        let v = Operand::Copy(v);
        // `x` where it is in range and the bound it passes elsewhere: `x & within | bound & past`,
        // with masks of all ones or none.
        let mut out = v.clone();
        for (op, bound, needed) in [(BinOp::Gt, max, most > max), (BinOp::Lt, min, least < min)] {
            if !needed {
                continue;
            }
            let past = self.rvalue_temp(Ty::Bool, Rvalue::Binary(op, v.clone(), cint(bound, from)));
            let past = self.cast_to(past, Ty::Bool, from);
            let past = self.rvalue_temp(from, Rvalue::Binary(BinOp::Sub, cint(0, from), past));
            let within = self.rvalue_temp(from, Rvalue::Unary(UnOp::BitNot, past.clone()));
            let kept = self.rvalue_temp(from, Rvalue::Binary(BinOp::BitAnd, out, within));
            let edge = Rvalue::Binary(BinOp::BitAnd, cint(bound, from), past);
            let edge = self.rvalue_temp(from, edge);
            out = self.rvalue_temp(from, Rvalue::Binary(BinOp::BitOr, kept, edge));
        }
        Some(self.cast_to(out, from, vto))
    }
}

/// The least and the greatest value of integer type `t`.
fn int_range(t: Ty) -> Option<(i128, i128)> {
    Some(match t {
        Ty::I64 => (i64::MIN as i128, i64::MAX as i128),
        Ty::U64 => (0, u64::MAX as i128),
        t => small_range(t)?,
    })
}

/// [`int_range`] of a type of at most 32 bits.
fn small_range(t: Ty) -> Option<(i128, i128)> {
    Some(match t {
        Ty::I8 => (i8::MIN as i128, i8::MAX as i128),
        Ty::I16 => (i16::MIN as i128, i16::MAX as i128),
        Ty::I32 => (i32::MIN as i128, i32::MAX as i128),
        Ty::U8 => (0, u8::MAX as i128),
        Ty::U16 => (0, u16::MAX as i128),
        Ty::U32 => (0, u32::MAX as i128),
        _ => return None,
    })
}
