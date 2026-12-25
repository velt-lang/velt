//! Operators on checked values, with what is known of them while compiling.

use velt_common::{Diagnostic, Span};

use super::constant::plain_op;
use super::sign::Sign;
use super::{Builder, Val, R};
use crate::gpu::fold::{self, Folded, NoValue};
use crate::gpu::ir::{BinOp, Builtin, Expr, Lit, Packed, TextureOp, Ty, UnOp};
use crate::hir;

impl Builder<'_, '_> {
    /// `made`, whose operands' values make `folded`: as it is written where the other side
    /// evaluates it to the same.
    pub(super) fn folded(&mut self, made: Expr, folded: Folded, span: Span) -> R<Val> {
        // Reports a value that can't be written.
        let lit = self.lit(folded.value, span)?;
        Ok(match folded.same {
            true => Val { e: made, ..lit },
            false => lit,
        })
    }

    pub(super) fn unary(&mut self, op: UnOp, x: Val, span: Span) -> R<Val> {
        let ty = x.ty;
        let folded = x.known.and_then(|k| fold::unary(op, k));
        let made = match (op, ty) {
            // A `u32` has no minus there.
            (UnOp::Neg, Ty::U32) => {
                let zero = Box::new(Expr::Lit(Lit::U32(0)));
                Expr::Binary(BinOp::Sub, zero, Box::new(x.e))
            }
            // `!(a < b)` stays: with a `NaN` it isn't `a >= b`.
            _ => Expr::Unary(op, Box::new(x.e)),
        };
        match folded {
            Some(f) => self.folded(made, f, span),
            None => Ok(Val {
                e: made,
                ty,
                known: None,
            }),
        }
    }

    /// `a op b`, both of one type.
    pub(super) fn binary(&mut self, op: hir::BinOp, a: Val, b: Val, span: Span) -> R<Val> {
        use hir::BinOp as B;
        match (op, a.ty) {
            (_, Ty::Struct(_)) => {
                return Err(self.refuse_with("compares whole structs", span, |d| {
                    d.with_note("compare their fields")
                }))
            }
            (B::Pow, Ty::F32) => return self.power(a, b, span),
            (B::Pow, _) => return Err(self.refuse("uses `**` on whole numbers", span)),
            // Shifted without its sign, the result taken as before.
            (B::UShr, Ty::I32) => {
                let bits = self.convert(Ty::U32, a, span)?;
                let shifted = self.shift(BinOp::Shr, bits, b, span)?;
                return self.convert(Ty::I32, shifted, span);
            }
            (B::UShr | B::Shr, _) => return self.shift(BinOp::Shr, a, b, span),
            (B::Shl, _) => return self.shift(BinOp::Shl, a, b, span),
            _ => {}
        }
        let op = plain_op(op).expect("ICE: the others are above");
        self.plain_binary(op, a, b, span)
    }

    fn shift(&mut self, op: BinOp, a: Val, count: Val, span: Span) -> R<Val> {
        let mut count = self.convert(Ty::U32, count, span)?;
        if let Some(Lit::U32(n)) = count.known {
            if n >= 32 || !matches!(count.e, Expr::Lit(_)) {
                count = self.lit(Lit::U32(n % 32), span)?;
            }
        }
        self.plain_binary(op, a, count, span)
    }

    pub(super) fn plain_binary(&mut self, op: BinOp, a: Val, b: Val, span: Span) -> R<Val> {
        let ty = if op.compares() { Ty::Bool } else { a.ty };
        if a.ty.is_int()
            && matches!(op, BinOp::Div | BinOp::Rem)
            && matches!(b.known, Some(Lit::I32(0) | Lit::U32(0)))
        {
            return Err(self.division_by_zero(span));
        }
        let folded = match (a.known, b.known) {
            (Some(x), Some(y)) => fold::binary(op, x, y),
            _ => None,
        };
        if op == BinOp::Rem && a.ty == Ty::I32 {
            return match folded {
                Some(Ok(f)) => self.lit(f.value, span),
                _ if self.is_from_0(&a.e) && self.is_from_0(&b.e) && b.known.is_some() => Ok(Val {
                    e: Expr::Binary(op, Box::new(a.e), Box::new(b.e)),
                    ty,
                    known: None,
                }),
                _ => Ok(self.signed_rest(a, b)),
            };
        }
        let inside = self.is_inside(op, &a, &b).then_some(Lit::Bool(true));
        let (a, b) = (Box::new(a.e), Box::new(b.e));
        let made = match (op, ty) {
            // No `&` and `|` of a `bool` where one isn't evaluated: neither has an effect.
            (BinOp::BitXor, Ty::Bool) => Expr::Binary(BinOp::NotEq, a, b),
            _ => Expr::Binary(op, a, b),
        };
        match folded {
            Some(Err(NoValue::DivisionByZero)) => Err(self.division_by_zero(span)),
            Some(Ok(f)) => self.folded(made, f, span),
            None => Ok(Val {
                e: made,
                ty,
                known: inside,
            }),
        }
    }

    /// Is `a op b` a bound that `a`, a whole number, always keeps: `a >= 0`, or `a < 4` for `i % 4`?
    fn is_inside(&self, op: BinOp, a: &Val, b: &Val) -> bool {
        let limit = match b.known {
            Some(Lit::I32(n)) => u32::try_from(n).ok(),
            Some(Lit::U32(n)) => Some(n),
            _ => None,
        };
        match (op, limit) {
            (BinOp::GtEq, Some(0)) => a.ty == Ty::U32 || self.is_from_0(&a.e),
            (BinOp::Lt, Some(n)) => self.most(&a.e).is_some_and(|k| k < n),
            _ => false,
        }
    }

    /// Is `e`, a whole number, known not to be below 0?
    fn is_from_0(&self, e: &Expr) -> bool {
        self.sign(e) != Sign::Any || self.most(e).is_some()
    }

    /// `a % b` with a sign, as `a - b * (a / b)`: some graphics cards give another number for `%`
    /// where one of the two is below 0, as the instruction WGSL's compilers use for it says nothing
    /// of that case. By 0 it is 0, as WGSL's.
    fn signed_rest(&mut self, mut a: Val, mut b: Val) -> Val {
        for v in [&mut a, &mut b] {
            if let (Expr::Unary(..), Some(known)) = (&v.e, v.known) {
                v.e = Expr::Lit(known);
            }
            if !matches!(v.e, Expr::Var(_) | Expr::Lit(_) | Expr::Const(_)) {
                let at = self.f.out.len();
                self.keep(v, at);
            }
        }
        let two = |op, a: &Expr, b: Expr| Expr::Binary(op, Box::new(a.clone()), Box::new(b));
        let times = two(BinOp::Mul, &b.e, two(BinOp::Div, &a.e, b.e.clone()));
        let rest = two(BinOp::Sub, &a.e, times);
        let e = match b.known {
            Some(_) => rest,
            None => {
                let zero = Expr::Lit(Lit::I32(0));
                let by_zero = two(BinOp::Eq, &b.e, zero.clone());
                Expr::Select(Box::new([by_zero, zero, rest]))
            }
        };
        Val {
            e,
            ty: Ty::I32,
            known: None,
        }
    }

    pub(super) fn division_by_zero(&mut self, span: Span) -> super::Reported {
        let d = Diagnostic::error("this divides a whole number by zero", span).with_note(
            "it stops the program on the processor, and has no meaning on the graphics card",
        );
        self.tell(d)
    }

    pub(super) fn convert(&mut self, ty: Ty, x: Val, span: Span) -> R<Val> {
        if x.ty == ty {
            return Ok(x);
        }
        if let Some(f) = x.known.and_then(|k| fold::convert(ty, k)) {
            return self.lit(f.value, span);
        }
        let e = match (ty, x.e) {
            // Back to where it came from, bits and all.
            (Ty::I32 | Ty::U32, Expr::Convert(Ty::I32 | Ty::U32, inner))
                if x.ty.is_int() && self.expr_ty(&inner) == ty =>
            {
                *inner
            }
            (_, e) => Expr::Convert(ty, Box::new(e)),
        };
        Ok(Val { e, ty, known: None })
    }

    /// The type of a checked expression.
    pub(super) fn expr_ty(&self, e: &Expr) -> Ty {
        use crate::gpu::ir::Array;
        match e {
            Expr::Lit(l) => l.ty(),
            Expr::Const(c) => self.program.consts[c.0].ty,
            Expr::Var(v) => self.f.vars[v.0].ty,
            Expr::Elem(Array::Const(c), _) => self.program.consts[c.0].ty,
            Expr::Elem(Array::Buffer(b), _) => self.program.buffers[b],
            Expr::Elem(Array::Local(v), _) => self.f.vars[v.0].ty,
            Expr::Len(_) => Ty::U32,
            Expr::Unary(_, x) => self.expr_ty(x),
            Expr::Binary(op, a, b) => match (op.compares(), self.expr_ty(a)) {
                (true, Ty::Vec(n) | Ty::Ints(n)) => Ty::Bools(n),
                (true, _) => match self.expr_ty(b) {
                    // `k < v`, a number for all parts.
                    Ty::Vec(n) | Ty::Ints(n) => Ty::Bools(n),
                    _ => Ty::Bool,
                },
                // A number or a matrix times a vector is one.
                (_, Ty::F32 | Ty::I32 | Ty::Mat(_)) => self.expr_ty(b),
                (_, ty) => ty,
            },
            Expr::Convert(ty, _) | Expr::Bits(ty, _) => *ty,
            Expr::Make(s, _) => Ty::Struct(*s),
            Expr::Field(_, s, k) => self.program.structs[s.0].fields[*k as usize].1,
            Expr::Select(xs) => self.expr_ty(&xs[1]),
            Expr::Nth(xs) => number_of(self.expr_ty(&xs[0])),
            Expr::Builtin(f, xs) => match f {
                Builtin::Equal | Builtin::Any | Builtin::All => Ty::Bool,
                Builtin::Dot | Builtin::Length | Builtin::Distance => Ty::F32,
                Builtin::Pack(_) => Ty::U32,
                Builtin::Unpack(Packed::Unorm8 | Packed::Snorm8) => Ty::Vec(4),
                Builtin::Unpack(_) => Ty::Vec(2),
                // `mix(a, b, t)` and `max(a, b)` give what they take.
                _ => self.expr_ty(&xs[0]),
            },
            Expr::Vec(n, _) => Ty::Vec(*n),
            Expr::List(t, _) => *t,
            Expr::Mat(n, _) => Ty::Mat(*n),
            Expr::Column(x, _) => match self.expr_ty(x) {
                Ty::Mat(n) => Ty::Vec(n),
                ty => ty,
            },
            Expr::Load(t, ..) | Expr::Store(t, ..) => *t,
            Expr::Ints(n, _) => Ty::Ints(*n),
            Expr::Bools(n, _) => Ty::Bools(*n),
            Expr::Texture(op, ..) => match op {
                TextureOp::Sample | TextureOp::SampleLevel | TextureOp::Load => Ty::Vec(4),
                TextureOp::Size => Ty::Ints(2),
                TextureOp::Compare | TextureOp::LoadDepth => Ty::F32,
                TextureOp::Layers | TextureOp::Samples => Ty::I32,
            },
            Expr::Part(x, _, n) => match (self.expr_ty(x), n) {
                (Ty::Ints(_), 1) => Ty::I32,
                (Ty::Bools(_), 1) => Ty::Bool,
                (Ty::Ints(_), n) => Ty::Ints(*n),
                (_, 1) => Ty::F32,
                (_, n) => Ty::Vec(*n),
            },
            Expr::Call(f, _) => self.program.funcs[f.0].ret.unwrap_or(Ty::Bool),
            Expr::AtomicAdd(b, _) => self.program.buffers[b],
        }
    }

    /// Whole numbers of different types compared, as `i < xs.length` compares them: by value.
    pub(super) fn compare_whole(&mut self, op: BinOp, a: Val, b: Val, span: Span) -> R<Val> {
        match (a.ty, b.ty) {
            (Ty::I32, Ty::U32) => {
                // Below 0 it is less than any `u32`.
                let zero = self.lit(Lit::I32(0), span)?;
                let bits = self.convert(Ty::U32, a.clone(), span)?;
                let rest = self.plain_binary(op, bits, b, span)?;
                let (sign, join) = match op {
                    BinOp::Lt | BinOp::LtEq | BinOp::NotEq => (BinOp::Lt, BinOp::Or),
                    _ => (BinOp::GtEq, BinOp::And),
                };
                let sign = self.plain_binary(sign, a, zero, span)?;
                self.plain_binary(join, sign, rest, span)
            }
            (Ty::U32, Ty::I32) => {
                let op = match op {
                    BinOp::Lt => BinOp::Gt,
                    BinOp::LtEq => BinOp::GtEq,
                    BinOp::Gt => BinOp::Lt,
                    BinOp::GtEq => BinOp::LtEq,
                    op => op,
                };
                self.compare_whole(op, b, a, span)
            }
            _ => self.plain_binary(op, a, b, span),
        }
    }
}

/// What the parts of a vector are.
pub(super) fn number_of(ty: Ty) -> Ty {
    match ty {
        Ty::Ints(_) => Ty::I32,
        Ty::Bools(_) => Ty::Bool,
        _ => Ty::F32,
    }
}
