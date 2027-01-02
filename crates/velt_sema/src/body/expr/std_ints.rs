//! Numbers that are integers from the standard library (`numbers::std_number`): a length alone, in
//! `+`, `-` or `*` with whole literals, and as an arm of `c ? a : b`, `a ?? b`, `a || b` and `a && b`,
//! whatever the condition is. Where an integer type that holds them is expected such a number is
//! the integer itself (`const n: i64 = c ? xs.length : 0`), each arm as it would be alone.
//!
//! `??`, `||` and `&&` read their left side through a variable of the compiler's, for which
//! `Frame::std_int_temps` keeps what it was made of. A variable of the program's is a `number`.

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, LocalId, TyId};

/// What a number computed from standard library integers and whole literals is made of.
#[derive(Clone, Debug, Default)]
pub(crate) struct StdInts {
    /// The types of the standard library's integers in it; none in a number of literals alone.
    from: Vec<TyId>,
    /// It may be a literal below 0, or a variable of the compiler's that holds a difference.
    negative: bool,
    /// It holds a difference (`xs.length - 1`): integer arithmetic where it is rebuilt, but a
    /// variable holds the `number`, and one below 0 would convert to 0 in an unsigned type.
    difference: bool,
}

impl StdInts {
    fn and(mut self, other: StdInts) -> StdInts {
        for t in other.from {
            if !self.from.contains(&t) {
                self.from.push(t);
            }
        }
        self.negative |= other.negative;
        self.difference |= other.difference;
        self
    }
}

impl FnCx<'_, '_> {
    /// `h`, a number computed from standard library integers, as integer arithmetic of type `t`
    /// when every value it can have fits: a standard library integer made a number
    /// (`std_number`) that fits `t` (`std_int_fits`), `+`, `-` or `*` of such integers and
    /// whole literals, with at least one such integer (`xs.length - 1`), and a choice between
    /// such numbers. The same operations on the integers themselves, with no round trip through
    /// `f64`; `Err` gives `h` back.
    pub(crate) fn std_int_as(&mut self, h: hir::Expr, t: TyId) -> Result<hir::Expr, hir::Expr> {
        let signed = self.cx.ty.int_ty(t).is_some_and(|i| i.is_signed());
        match self.std_ints(&h) {
            // A tree of literals alone is a number as written.
            Some(i)
                if !i.from.is_empty()
                    && (signed || !i.negative)
                    && i.from.iter().all(|&s| self.std_int_fits(s, t)) =>
            {
                Ok(self.std_int_rebuilt(h, t))
            }
            _ => Err(h),
        }
    }

    /// Notes what the compiler's variable `l` is made of: `init`, or what `init` holds if not nothing.
    pub(super) fn note_std_ints(&mut self, l: LocalId, init: &hir::Expr) {
        let f64_ = self.cx.ty.f64;
        if self.cx.ty.core(init.ty).unwrap_or(init.ty) != f64_ {
            return;
        }
        if let Some(mut i) = self.present_std_ints(init) {
            i.negative |= i.difference;
            self.f.std_int_temps.insert(l, i);
        }
    }

    /// What `h` is made of, a number that `std_int_as` takes; `None`: another value.
    fn std_ints(&self, h: &hir::Expr) -> Option<StdInts> {
        let literal = |negative| StdInts {
            negative,
            ..StdInts::default()
        };
        if h.ty == self.cx.ty.never {
            return Some(literal(false));
        }
        match &h.kind {
            H::Cast(x) if self.is_std_api_value(x) => Some(StdInts {
                from: vec![x.ty],
                ..StdInts::default()
            }),
            H::Lit(l) if whole(l) => Some(literal(false)),
            H::Unary {
                op: hir::UnOp::Neg,
                expr,
            } => match &expr.kind {
                H::Lit(l) if whole(l) && !zero(l) => Some(literal(true)),
                _ => None,
            },
            H::Binary {
                op: op @ (hir::BinOp::Add | hir::BinOp::Sub | hir::BinOp::Mul),
                lhs,
                rhs,
            } if h.ty == self.cx.ty.f64 => {
                let mut i = self.std_ints(lhs)?.and(self.std_ints(rhs)?);
                i.difference |= *op == hir::BinOp::Sub;
                Some(i)
            }
            H::If { then, els, .. } => Some(self.std_ints(then)?.and(self.std_ints(els)?)),
            H::Match { arms, .. } => (arms.iter()).try_fold(literal(false), |all, a| {
                Some(all.and(self.std_ints(&a.body)?))
            }),
            H::Block(hir::Block { value: Some(v), .. }) => self.std_ints(v),
            H::Local(l, _) => self.f.std_int_temps.get(l).cloned(),
            H::UnwrapSome(x, _) => self.present_std_ints(x),
            _ => None,
        }
    }

    /// What `h`, a number or nothing, is made of where it is a number.
    fn present_std_ints(&self, h: &hir::Expr) -> Option<StdInts> {
        if self.cx.ty.core(h.ty).is_none() {
            return self.std_ints(h);
        }
        match &h.kind {
            H::Lit(hir::Lit::Null) => Some(StdInts::default()),
            H::WrapSome(x) => self.present_std_ints(x),
            H::If { then, els, .. } => {
                Some((self.present_std_ints(then)?).and(self.present_std_ints(els)?))
            }
            H::Match { arms, .. } => (arms.iter()).try_fold(StdInts::default(), |all, a| {
                Some(all.and(self.present_std_ints(&a.body)?))
            }),
            H::Block(hir::Block { value: Some(v), .. }) => self.present_std_ints(v),
            H::Local(l, _) => self.f.std_int_temps.get(l).cloned(),
            _ => None,
        }
    }

    // `h`, a number `std_ints` accepted, rebuilt in integer type `t`.
    fn std_int_rebuilt(&mut self, h: hir::Expr, t: TyId) -> hir::Expr {
        if h.ty == self.cx.ty.never {
            return h;
        }
        let span = h.span;
        let kind = match h.kind {
            H::Cast(x) => return self.int_as(*x, t),
            H::Lit(hir::Lit::Float(v)) => H::Lit(hir::Lit::Int(velt_common::U128::new(v as u128))),
            H::Unary { op, expr } => H::Unary {
                op,
                expr: Box::new(self.std_int_rebuilt(*expr, t)),
            },
            H::Binary { op, lhs, rhs } => H::Binary {
                op,
                lhs: Box::new(self.std_int_rebuilt(*lhs, t)),
                rhs: Box::new(self.std_int_rebuilt(*rhs, t)),
            },
            H::If { cond, then, els } => H::If {
                cond,
                then: Box::new(self.std_int_rebuilt(*then, t)),
                els: Box::new(self.std_int_rebuilt(*els, t)),
            },
            H::Match { scrutinee, arms } => H::Match {
                scrutinee,
                arms: (arms.into_iter())
                    .map(|a| hir::Arm {
                        body: self.std_int_rebuilt(a.body, t),
                        ..a
                    })
                    .collect(),
            },
            H::Block(mut b) => {
                b.value = (b.value).map(|v| Box::new(self.std_int_rebuilt(*v, t)));
                H::Block(b)
            }
            // The number the variable holds is the integer it was made from: exact.
            H::Local(..) | H::UnwrapSome(..) => H::Cast(Box::new(h)),
            kind => kind,
        };
        self.mk(kind, t, span)
    }
}

/// Is `l` a whole number of 0 or more that a `number` holds exactly?
fn whole(l: &hir::Lit) -> bool {
    match l {
        hir::Lit::Float(v) => v.fract() == 0.0 && *v >= 0.0 && *v < 9.0e15,
        hir::Lit::Int(n) => n.get() < 9_000_000_000_000_000,
        _ => false,
    }
}

fn zero(l: &hir::Lit) -> bool {
    matches!(l, hir::Lit::Int(n) if n.get() == 0) || matches!(l, hir::Lit::Float(v) if *v == 0.0)
}
