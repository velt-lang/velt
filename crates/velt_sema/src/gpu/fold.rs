//! Expressions of constants. A graphics card's language evaluates them while it makes the program,
//! and refuses there what an ordinary expression may do: an overflow, a division by zero, a shift
//! by 32 (docs/internals/design/gpu.md "What it means there"). So they are evaluated here, as Velt
//! does, and one that the other side would refuse is written as its value.

use super::ir::{BinOp, Builtin, Lit, Ty, UnOp};

/// A constant expression's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Folded {
    pub value: Lit,
    /// The expression may stand as it is written: evaluated on the other side it is this value.
    pub same: bool,
}

/// Why an expression of constants has no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoValue {
    DivisionByZero,
}

fn same(value: Lit) -> Folded {
    Folded { value, same: true }
}

pub(crate) fn unary(op: UnOp, x: Lit) -> Option<Folded> {
    Some(match (op, x) {
        (UnOp::Neg, Lit::F32(x)) => same(Lit::F32(-x)),
        (UnOp::Neg, Lit::I32(x)) => Folded {
            value: Lit::I32(x.wrapping_neg()),
            same: x != i32::MIN,
        },
        // No minus on a `u32` there.
        (UnOp::Neg, Lit::U32(x)) => Folded {
            value: Lit::U32(x.wrapping_neg()),
            same: false,
        },
        (UnOp::BitNot, Lit::I32(x)) => same(Lit::I32(!x)),
        (UnOp::BitNot, Lit::U32(x)) => same(Lit::U32(!x)),
        (UnOp::Not, Lit::Bool(x)) => same(Lit::Bool(!x)),
        _ => return None,
    })
}

/// `a op b`; `None` for a combination of types no operator takes.
pub(crate) fn binary(op: BinOp, a: Lit, b: Lit) -> Option<Result<Folded, NoValue>> {
    let folded = match (a, b) {
        (Lit::F32(a), Lit::F32(b)) => float(op, a, b)?,
        (Lit::I32(a), Lit::I32(b)) => {
            if matches!(op, BinOp::Div | BinOp::Rem) && b == 0 {
                return Some(Err(NoValue::DivisionByZero));
            }
            signed(op, a, b)?
        }
        (Lit::U32(a), Lit::U32(b)) => {
            if matches!(op, BinOp::Div | BinOp::Rem) && b == 0 {
                return Some(Err(NoValue::DivisionByZero));
            }
            unsigned(op, a, b)?
        }
        (Lit::I32(a), Lit::U32(b)) => match op {
            // The bits that are shifted out must all be the sign's.
            BinOp::Shl => Folded {
                value: Lit::I32(a.wrapping_shl(b)),
                same: b < 32 && (a.wrapping_shl(b) >> b) == a,
            },
            BinOp::Shr => Folded {
                value: Lit::I32(a.wrapping_shr(b)),
                same: b < 32,
            },
            _ => return None,
        },
        (Lit::Bool(a), Lit::Bool(b)) => same(Lit::Bool(match op {
            BinOp::And | BinOp::BitAnd => a & b,
            BinOp::Or | BinOp::BitOr => a | b,
            BinOp::Eq => a == b,
            BinOp::NotEq | BinOp::BitXor => a != b,
            _ => return None,
        })),
        _ => return None,
    };
    Some(Ok(folded))
}

fn compare<T: PartialOrd>(op: BinOp, a: T, b: T) -> Option<Folded> {
    Some(same(Lit::Bool(match op {
        BinOp::Eq => a == b,
        BinOp::NotEq => a != b,
        BinOp::Lt => a < b,
        BinOp::LtEq => a <= b,
        BinOp::Gt => a > b,
        BinOp::GtEq => a >= b,
        _ => return None,
    })))
}

fn float(op: BinOp, a: f32, b: f32) -> Option<Folded> {
    let value = match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        BinOp::Rem => a % b,
        _ => return compare(op, a, b),
    };
    Some(Folded {
        value: Lit::F32(value),
        same: value.is_finite() && op != BinOp::Rem,
    })
}

fn signed(op: BinOp, a: i32, b: i32) -> Option<Folded> {
    let (value, over) = match op {
        BinOp::Add => a.overflowing_add(b),
        BinOp::Sub => a.overflowing_sub(b),
        BinOp::Mul => a.overflowing_mul(b),
        BinOp::Div => a.overflowing_div(b),
        BinOp::Rem => a.overflowing_rem(b),
        BinOp::BitAnd => (a & b, false),
        BinOp::BitOr => (a | b, false),
        BinOp::BitXor => (a ^ b, false),
        _ => return compare(op, a, b),
    };
    Some(Folded {
        value: Lit::I32(value),
        same: !over,
    })
}

fn unsigned(op: BinOp, a: u32, b: u32) -> Option<Folded> {
    let (value, over) = match op {
        BinOp::Add => a.overflowing_add(b),
        BinOp::Sub => a.overflowing_sub(b),
        BinOp::Mul => a.overflowing_mul(b),
        BinOp::Div => (a / b, false),
        BinOp::Rem => (a % b, false),
        BinOp::BitAnd => (a & b, false),
        BinOp::BitOr => (a | b, false),
        BinOp::BitXor => (a ^ b, false),
        BinOp::Shl => (a.wrapping_shl(b), b >= 32 || a.leading_zeros() < b),
        BinOp::Shr => (a.wrapping_shr(b), b >= 32),
        _ => return compare(op, a, b),
    };
    Some(Folded {
        value: Lit::U32(value),
        same: !over,
    })
}

/// A builtin of constants, computed in `f64` as Velt does; none is refused there but one without a
/// result. `None` for a wrong number of them.
pub(crate) fn builtin(f: Builtin, args: &[f32]) -> Option<Folded> {
    let x = f64::from(*args.first()?);
    let y = args.get(1).copied().map(f64::from);
    let value = match f {
        Builtin::Abs => x.abs(),
        Builtin::Acos => x.acos(),
        Builtin::Acosh => x.acosh(),
        Builtin::Asin => x.asin(),
        Builtin::Asinh => x.asinh(),
        Builtin::Atan => x.atan(),
        Builtin::Atanh => x.atanh(),
        Builtin::Ceil => x.ceil(),
        Builtin::Cos => x.cos(),
        Builtin::Cosh => x.cosh(),
        Builtin::Exp => x.exp(),
        Builtin::Floor => x.floor(),
        Builtin::Log => x.ln(),
        Builtin::Log2 => x.log2(),
        Builtin::Sin => x.sin(),
        Builtin::Sinh => x.sinh(),
        Builtin::Sqrt => x.sqrt(),
        Builtin::Tan => x.tan(),
        Builtin::Tanh => x.tanh(),
        Builtin::Trunc => x.trunc(),
        Builtin::Sign if x == 0.0 => x,
        Builtin::Sign => x.signum(),
        Builtin::Atan2 => x.atan2(y?),
        Builtin::Max => x.max(y?),
        Builtin::Min => x.min(y?),
        Builtin::Pow => x.powf(y?),
        Builtin::Fract => x - x.floor(),
        Builtin::Step => f64::from(x <= y?),
        Builtin::Exp2 => x.exp2(),
        Builtin::InverseSqrt => 1.0 / x.sqrt(),
        Builtin::RoundEven => x.round_ties_even(),
        // As velt/gpu's functions, which count in `f32`.
        Builtin::Clamp => x.max(y?).min(args.get(2).copied()?.into()),
        Builtin::Mix => {
            let [a, b, t] = args else { return None };
            (a * (1.0 - t) + b * t).into()
        }
        Builtin::Smoothstep => {
            let [low, high, x] = args else { return None };
            let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
            (t * t * (3.0 - 2.0 * t)).into()
        }
        // What a vector is made of isn't followed.
        Builtin::Cross
        | Builtin::Distance
        | Builtin::Any
        | Builtin::All
        | Builtin::Dot
        | Builtin::Equal
        | Builtin::Length
        | Builtin::Normalize
        | Builtin::Reflect
        | Builtin::Refract
        | Builtin::ReverseBits
        | Builtin::Pack(_)
        | Builtin::Unpack(_)
        | Builtin::Transpose => return None,
    } as f32;
    Some(Folded {
        value: Lit::F32(value),
        same: value.is_finite(),
    })
}

/// `x as ty`, as Velt converts.
pub(crate) fn convert(ty: Ty, x: Lit) -> Option<Folded> {
    let value = match (x, ty) {
        (Lit::F32(x), Ty::F32) => Lit::F32(x),
        (Lit::F32(x), Ty::I32) => Lit::I32(x as i32),
        (Lit::F32(x), Ty::U32) => Lit::U32(x as u32),
        (Lit::I32(x), Ty::F32) => Lit::F32(x as f32),
        (Lit::I32(x), Ty::I32) => Lit::I32(x),
        (Lit::I32(x), Ty::U32) => Lit::U32(x as u32),
        (Lit::U32(x), Ty::F32) => Lit::F32(x as f32),
        (Lit::U32(x), Ty::I32) => Lit::I32(x as i32),
        (Lit::U32(x), Ty::U32) => Lit::U32(x),
        (Lit::Bool(x), Ty::I32) => Lit::I32(x.into()),
        (Lit::Bool(x), Ty::U32) => Lit::U32(x.into()),
        (Lit::Bool(x), Ty::Bool) => Lit::Bool(x),
        _ => return None,
    };
    // Always as the value: `3u` reads better than `u32(3i)`, and out of range is refused there.
    Some(Folded { value, same: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(op: BinOp, a: i32, b: i32) -> (Lit, bool) {
        let f = binary(op, Lit::I32(a), Lit::I32(b)).unwrap().unwrap();
        (f.value, f.same)
    }

    #[test]
    fn an_overflow_is_written_as_its_value() {
        assert_eq!(int(BinOp::Add, i32::MAX, 1), (Lit::I32(i32::MIN), false));
        assert_eq!(int(BinOp::Div, i32::MIN, -1), (Lit::I32(i32::MIN), false));
        assert_eq!(int(BinOp::Rem, i32::MIN, -1), (Lit::I32(0), false));
        assert_eq!(int(BinOp::Mul, 6, 7), (Lit::I32(42), true));
        let zero = binary(BinOp::Rem, Lit::U32(1), Lit::U32(0));
        assert_eq!(zero, Some(Err(NoValue::DivisionByZero)));
    }

    #[test]
    fn a_shift_takes_its_count_modulo_32() {
        let shl = |a, n| {
            let f = binary(BinOp::Shl, Lit::I32(a), Lit::U32(n))
                .unwrap()
                .unwrap();
            (f.value, f.same)
        };
        assert_eq!(shl(1, 33), (Lit::I32(2), false));
        assert_eq!(shl(1, 31), (Lit::I32(i32::MIN), false));
        assert_eq!(shl(-1, 4), (Lit::I32(-16), true));
        assert_eq!(shl(3, 4), (Lit::I32(48), true));
    }

    #[test]
    fn a_float_keeps_in_range() {
        let f = |x| convert(Ty::I32, Lit::F32(x)).unwrap().value;
        assert_eq!(f(1e20), Lit::I32(i32::MAX));
        assert_eq!(f(-3.7), Lit::I32(-3));
        assert_eq!(f(f32::NAN), Lit::I32(0));
        let huge = binary(BinOp::Mul, Lit::F32(1e38), Lit::F32(10.0)).unwrap();
        assert!(!huge.unwrap().same);
    }
}
