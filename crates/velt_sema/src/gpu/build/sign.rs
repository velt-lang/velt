//! Which numbers can't be below 0: `Math.max(x, 0)`, a length, a square. WGSL's `pow` is only for a
//! base above 0, and for one that is 0 with an exponent above it, so what keeps the rest right is
//! left out where a number's sign is known ([`super::math`]).
//!
//! A `NaN` isn't followed: a graphics card may take it not to occur.

use super::Builder;
use crate::gpu::ir::{BinOp, Builtin, Expr, Lit, Packed, Ty, UnOp, VarId};

/// What is known of a number, or of each part of a vector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Sign {
    #[default]
    Any,
    /// 0 or above.
    NotBelow,
    /// Above 0.
    Above,
}

use Sign::{Above, Any, NotBelow};

impl Sign {
    fn of(l: Lit) -> Sign {
        match l {
            Lit::F32(x) if x > 0.0 => Above,
            Lit::F32(x) if x == 0.0 && x.is_sign_positive() => NotBelow,
            Lit::I32(x) if x > 0 => Above,
            Lit::I32(0) | Lit::U32(0) => NotBelow,
            Lit::U32(_) => Above,
            _ => Any,
        }
    }
}

impl Builder<'_, '_> {
    /// Remembers the sign of `e`, what the variable `v` always is.
    pub(super) fn learn_sign(&mut self, v: VarId, e: &Expr) {
        let sign = self.sign(e);
        if sign != Any {
            self.f.signs.insert(v, sign);
        }
    }

    pub(super) fn sign(&self, e: &Expr) -> Sign {
        // A result that may round down to 0.
        let least = |s: Sign| s.min(NotBelow);
        let all = |xs: &[Expr]| xs.iter().map(|x| self.sign(x)).min().unwrap_or(Any);
        match e {
            Expr::Lit(l) => Sign::of(*l),
            Expr::Const(c) => {
                let values = &self.program.consts[c.0].values;
                values.iter().map(|l| Sign::of(*l)).min().unwrap_or(Any)
            }
            Expr::Var(v) => self.f.signs.get(v).copied().unwrap_or_default(),
            Expr::Len(_) => NotBelow,
            Expr::Vec(_, xs) | Expr::Ints(_, xs) => all(xs),
            Expr::Part(x, ..) | Expr::Load(_, _, x) | Expr::Column(x, _) => self.sign(x),
            Expr::Nth(xs) => self.sign(&xs[0]),
            // A `U32` has no sign, and a whole number above 0 is 1 or more.
            Expr::Convert(Ty::F32 | Ty::Vec(_), x) => match self.expr_ty(x) {
                Ty::U32 => self.sign(x).max(NotBelow),
                _ => self.sign(x),
            },
            Expr::Select(xs) => self.sign(&xs[1]).min(self.sign(&xs[2])),
            Expr::Unary(UnOp::Neg | UnOp::Not, _) => Any,
            Expr::Binary(op, a, b) => {
                // In whole numbers a sum may start again from below.
                if !matches!(self.expr_ty(e), Ty::F32 | Ty::Vec(_)) {
                    return Any;
                }
                let (x, y) = (self.sign(a), self.sign(b));
                match op {
                    BinOp::Add if x.min(y) >= NotBelow => x.max(y),
                    BinOp::Mul if a == b && !matches!(self.expr_ty(a), Ty::Mat(_)) => NotBelow,
                    BinOp::Mul | BinOp::Div => least(x.min(y)),
                    BinOp::Rem => least(x),
                    _ => Any,
                }
            }
            Expr::Builtin(f, xs) => self.sign_of_builtin(*f, xs),
            _ => Any,
        }
    }

    fn sign_of_builtin(&self, f: Builtin, xs: &[Expr]) -> Sign {
        let of = |k: usize| xs.get(k).map_or(Any, |x| self.sign(x));
        match f {
            Builtin::Abs => of(0).max(NotBelow),
            Builtin::Max => of(0).max(of(1)),
            Builtin::Min => of(0).min(of(1)),
            // `high` where `low` is above it.
            Builtin::Clamp => of(1).min(of(2)),
            Builtin::Floor | Builtin::Trunc | Builtin::RoundEven => of(0).min(NotBelow),
            Builtin::Ceil | Builtin::Sign => of(0),
            Builtin::Exp
            | Builtin::Sqrt
            | Builtin::Cosh
            | Builtin::Fract
            | Builtin::Length
            | Builtin::Distance
            | Builtin::Smoothstep
            | Builtin::Step
            | Builtin::Exp2
            | Builtin::InverseSqrt
            | Builtin::Unpack(Packed::Unorm8 | Packed::Unorm16) => NotBelow,
            Builtin::Dot if xs.len() == 2 && xs[0] == xs[1] => NotBelow,
            Builtin::Dot => of(0).min(of(1)).min(NotBelow),
            Builtin::Pow => of(0).min(NotBelow),
            _ => Any,
        }
    }
}
