//! `Math` on `f32`s, which every graphics card has functions for. They are less exact than the
//! processor's, and where one means something else (a negative base of `pow`) what is printed means
//! JavaScript's (docs/internals/design/gpu.md "`Math`").
//!
//! Sema gives an `f32` call of `Math` one of three forms (body/expr/math_f32.rs): an operation of
//! the compiler, a hook (`min`, `sin`, `exp`, …), or the `number` function converted back:
//! `Math.atan(x as number) as f32`, where no `f64` need be.

use velt_common::{std_hook, std_item, Span};

use super::sign::Sign;
use super::{Builder, Reported, Val, R};
use crate::defs::DefInfo;
use crate::gpu::fold;
use crate::gpu::ir::{BinOp, Builtin, Expr, Lit, Ty, UnOp};
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic};

/// `Math`'s functions of `number`s that are one function there.
const SAME: &[(&str, Builtin)] = &[
    ("acos", Builtin::Acos),
    ("acosh", Builtin::Acosh),
    ("asin", Builtin::Asin),
    ("asinh", Builtin::Asinh),
    ("atan", Builtin::Atan),
    ("atan2", Builtin::Atan2),
    ("atanh", Builtin::Atanh),
    ("cos", Builtin::Cos),
    ("cosh", Builtin::Cosh),
    ("exp", Builtin::Exp),
    ("log", Builtin::Log),
    ("log2", Builtin::Log2),
    ("sin", Builtin::Sin),
    ("sinh", Builtin::Sinh),
    ("tan", Builtin::Tan),
    ("tanh", Builtin::Tanh),
];

fn float(x: f32) -> Expr {
    Expr::Lit(Lit::F32(x))
}

fn two(op: BinOp, a: Expr, b: Expr) -> Expr {
    Expr::Binary(op, Box::new(a), Box::new(b))
}

fn select(cond: Expr, then: Expr, els: Expr) -> Expr {
    Expr::Select(Box::new([cond, then, els]))
}

fn runtime(e: Expr) -> Val {
    Val {
        e,
        ty: Ty::F32,
        known: None,
    }
}

impl Builder<'_, '_> {
    /// `x`, the `number` a function of `Math` gives, converted to an `f32`: `None` when it is
    /// something else.
    pub(super) fn math_cast(&mut self, x: &hir::Expr, span: Span) -> Option<R<Val>> {
        let H::Call {
            callee: Callee::Def(d, _),
            args,
        } = &x.kind
        else {
            return None;
        };
        let name = self.math_name(*d)?;
        Some(self.math_call(&name, args, span))
    }

    /// The name of `d` when it is a function of std's `Math`.
    fn math_name(&self, d: DefId) -> Option<String> {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let (module, item) = f.name.rsplit_once("::")?;
        let name = item.strip_prefix("Math.")?;
        velt_common::std_modules::is_std(module).then(|| name.to_string())
    }

    fn math_call(&mut self, name: &str, args: &[hir::Expr], span: Span) -> R<Val> {
        // `hypot`'s rest is an array of its own.
        let args = match args.split_last() {
            Some((last, rest)) if matches!(&last.kind, H::ArrayLit(xs) if xs.is_empty()) => rest,
            _ => args,
        };
        // `Math.min(x)` and `Math.max(x)`, whose second parameter is infinite when left out, are `x`.
        if let ("min" | "max", [x, left_out]) = (name, args) {
            let other = self.value(left_out).and_then(|v| v.to(Ty::F32));
            if matches!(other, Some(Lit::F32(y)) if y.is_infinite() && (y > 0.0) == (name == "min"))
            {
                return self.math_arg(x);
            }
        }
        let mut vals: Vec<Val> = vec![];
        for a in args {
            let at = self.f.out.len();
            let v = self.math_arg(a)?;
            if self.f.out.len() > at {
                self.keep_before(&mut vals, at);
            }
            vals.push(v);
        }
        if let Some((_, f)) = SAME.iter().find(|(n, _)| *n == name) {
            return self.builtin(*f, vals, span);
        }
        match (name, &mut vals[..]) {
            ("pow", [_, _]) => {
                let y = vals.pop().ok_or(Reported)?;
                let x = vals.pop().ok_or(Reported)?;
                self.power(x, y, span)
            }
            ("hypot", _) => {
                // The parameters left out are 0.
                vals.retain(|v| v.known != Some(Lit::F32(0.0)));
                let mut sum = None;
                for v in vals {
                    let square = self.square(v);
                    sum = Some(match sum {
                        Some(s) => two(BinOp::Add, s, square),
                        None => square,
                    });
                }
                let sum = sum.unwrap_or(float(0.0));
                Ok(runtime(Expr::Builtin(Builtin::Sqrt, vec![sum])))
            }
            ("abs" | "ceil" | "floor" | "max" | "min" | "round" | "sign" | "sqrt" | "trunc", _) => {
                let does = format!("calls `Math.{name}` with a `number`, an `f64`");
                Err(self.refuse_with(&does, span, |d| {
                    d.with_note(
                        "with `f32`s alone, and number literals beside them, it gives an `f32`",
                    )
                }))
            }
            _ => Err(self.no_function(name, span)),
        }
    }

    fn no_function(&mut self, name: &str, span: Span) -> Reported {
        let does = format!("calls `Math.{name}`");
        self.refuse_with(&does, span, |d| {
            d.with_note("a graphics card has no function for it")
        })
    }

    /// An argument: an `f32` that was made a `number`, or a constant.
    fn math_arg(&mut self, a: &hir::Expr) -> R<Val> {
        if let H::Cast(x) = &a.kind {
            if self.plain_ty(x.ty) == Some(Ty::F32) {
                return self.expr(x);
            }
        }
        match self.value(a).and_then(|v| v.to(Ty::F32)) {
            Some(l) => self.lit(l, a.span),
            None => Err(self.refuse_value(a)),
        }
    }

    pub(super) fn builtin(&mut self, f: Builtin, args: Vec<Val>, span: Span) -> R<Val> {
        let known: Option<Vec<f32>> = (args.iter())
            .map(|v| match v.known {
                Some(Lit::F32(x)) => Some(x),
                _ => None,
            })
            .collect();
        let made = Expr::Builtin(f, args.into_iter().map(|v| v.e).collect());
        match known.and_then(|k| fold::builtin(f, &k)) {
            Some(folded) => self.folded(made, folded, span),
            None => Ok(runtime(made)),
        }
    }

    /// `v` where it is written more than once: a variable, unless it is as short as one.
    fn once(&mut self, mut v: Val) -> Val {
        if !v.e.is_short() {
            let at = self.f.out.len();
            self.keep(&mut v, at);
        }
        v
    }

    fn square(&mut self, v: Val) -> Expr {
        let v = self.once(v);
        two(BinOp::Mul, v.e.clone(), v.e)
    }

    /// `x ** y`. There `pow` is only for `x` above 0, being `exp2(y * log2(x))`, and for 0 with `y`
    /// above it. What makes the rest right is left out where their signs are known ([`super::sign`]).
    pub(super) fn power(&mut self, x: Val, y: Val, span: Span) -> R<Val> {
        if let (Some(Lit::F32(a)), Some(Lit::F32(b))) = (x.known, y.known) {
            return self.lit(Lit::F32(f64::from(a).powf(b.into()) as f32), span);
        }
        let abs = |e: &Expr| Expr::Builtin(Builtin::Abs, vec![e.clone()]);
        let pow = |x: Expr, y: Expr| Expr::Builtin(Builtin::Pow, vec![x, y]);
        let minus = |e: Expr| Expr::Unary(UnOp::Neg, Box::new(e));
        let below = |x: &Val| two(BinOp::Lt, x.e.clone(), float(0.0));
        let (base, up) = (self.sign(&x.e), self.sign(&y.e));
        let Some(Lit::F32(n)) = y.known else {
            if base == Sign::Above || base == Sign::NotBelow && up == Sign::Above {
                return Ok(runtime(pow(x.e, y.e)));
            }
            let (mut x, at) = (x, self.f.out.len());
            let y = self.once(y);
            if self.f.out.len() > at {
                self.keep_before(std::slice::from_mut(&mut x), at);
            }
            if base == Sign::NotBelow {
                let none = two(BinOp::Eq, y.e.clone(), float(0.0));
                return Ok(runtime(select(none, float(1.0), pow(x.e, y.e))));
            }
            let x = self.once(x);
            let p = self.once(runtime(pow(abs(&x.e), y.e.clone())));
            // A negative base has the sign of an odd power.
            let half = two(BinOp::Rem, abs(&y.e), float(2.0));
            let odd = two(BinOp::Eq, half, float(1.0));
            let flips = two(BinOp::And, below(&x), odd);
            let signed = select(flips, minus(p.e.clone()), p.e);
            let none = two(BinOp::Eq, y.e, float(0.0));
            return Ok(runtime(select(none, float(1.0), signed)));
        };
        if n == 0.0 {
            return self.lit(Lit::F32(1.0), span);
        }
        if n == 1.0 {
            return Ok(x);
        }
        if n == 2.0 {
            return Ok(runtime(self.square(x)));
        }
        let exponent = float(n);
        if n.fract() != 0.0 || base != Sign::Any {
            return Ok(runtime(pow(x.e, exponent)));
        }
        let x = self.once(x);
        let p = pow(abs(&x.e), exponent);
        Ok(match n % 2.0 == 0.0 {
            true => runtime(p),
            false => {
                let p = self.once(runtime(p));
                runtime(select(below(&x), minus(p.e.clone()), p.e))
            }
        })
    }

    /// The hooks of `Math`'s functions of `f32`s: `None` when `d` is none of them.
    pub(super) fn math_hook(&mut self, d: DefId, args: &[hir::Expr], span: Span) -> Option<R<Val>> {
        let f = match self.cx.try_fn(d).map(|f| f.name.as_str()) {
            Some(std_item!(gpu_fract, "fract")) => Builtin::Fract,
            Some(std_item!(gpu_pow, "pow")) => return Some(self.own_pow(args, span)),
            Some(std_item!(gpu_blend, "clamp")) => return Some(self.clamp(args, span)),
            Some(std_item!(gpu_blend, "mix")) => Builtin::Mix,
            Some(std_item!(gpu_blend, "smoothstep")) => return Some(self.smoothstep(args, span)),
            Some(std_hook!(math_min_f32)) => Builtin::Min,
            Some(std_hook!(math_max_f32)) => Builtin::Max,
            Some(std_hook!(math_sign_f32)) => Builtin::Sign,
            Some(std_hook!(math_cos_f32)) => Builtin::Cos,
            Some(std_hook!(math_cosh_f32)) => Builtin::Cosh,
            Some(std_hook!(math_exp_f32)) => Builtin::Exp,
            Some(std_hook!(math_log_f32)) => Builtin::Log,
            Some(std_hook!(math_log2_f32)) => Builtin::Log2,
            Some(std_hook!(math_sin_f32)) => Builtin::Sin,
            Some(std_hook!(math_sinh_f32)) => Builtin::Sinh,
            Some(std_hook!(math_tan_f32)) => Builtin::Tan,
            Some(std_hook!(math_tanh_f32)) => Builtin::Tanh,
            Some(std_hook!(math_expm1_f32)) => return Some(Err(self.no_function("expm1", span))),
            Some(std_hook!(math_log10_f32)) => return Some(Err(self.no_function("log10", span))),
            _ => return None,
        };
        Some(match self.values(args.iter()) {
            Ok(vals) => self.builtin(f, vals, span),
            Err(r) => Err(r),
        })
    }

    /// `pow(x, y)` of velt/gpu: the card's own, for an `x` that isn't below 0.
    fn own_pow(&mut self, args: &[hir::Expr], span: Span) -> R<Val> {
        let vals = self.values(args.iter())?;
        if matches!(vals.first().and_then(|x| x.known), Some(Lit::F32(x)) if x < 0.0) {
            return Err(
                self.refuse_with("calls `pow` with a base below 0", span, |d| {
                    d.with_note("it is for a base from 0 on: `Math.pow` takes any")
                }),
            );
        }
        match &vals[..] {
            // Two constants there would have to be in its range as well.
            [x, y] if x.known.is_some() && y.known.is_some() => {
                self.power(x.clone(), y.clone(), span)
            }
            _ => self.builtin(Builtin::Pow, vals, span),
        }
    }

    /// `clamp(x, low, high)` of numbers.
    fn clamp(&mut self, args: &[hir::Expr], span: Span) -> R<Val> {
        let vals = self.values(args.iter())?;
        let [x, low, high] = <[Val; 3]>::try_from(vals).map_err(|_| Reported)?;
        if self.crossed(&low, &high, 1) {
            let from = self.builtin(Builtin::Max, vec![x, low], span)?;
            return self.builtin(Builtin::Min, vec![from, high], span);
        }
        self.builtin(Builtin::Clamp, vec![x, low, high], span)
    }

    /// Has `low` a part above that of `high`, both `n` numbers, by what is known while compiling?
    /// There `clamp` may then give the one in the middle, and refuses two constants. `true`, too, for
    /// constants whose numbers aren't known here.
    pub(super) fn crossed(&self, low: &Val, high: &Val, n: u8) -> bool {
        let known = |v: &Val, k: u8| match n {
            1 => v.known,
            _ => self.part(v.e.clone(), k.into()).known,
        };
        let constants = low.e.is_constant() && high.e.is_constant();
        (0..n).any(|k| match (known(low, k), known(high, k)) {
            (Some(Lit::F32(a)), Some(Lit::F32(b))) => a > b,
            (Some(Lit::I32(a)), Some(Lit::I32(b))) => a > b,
            _ => constants,
        })
    }

    /// `smoothstep(low, high, x)`, which there is nothing for the same `low` and `high`.
    fn smoothstep(&mut self, args: &[hir::Expr], span: Span) -> R<Val> {
        let vals = self.values(args.iter())?;
        if let [low, high, _] = &vals[..] {
            if low.known.is_some() && low.known == high.known {
                return Err(self.refuse_with(
                    "calls `smoothstep` with a `low` that is its `high`",
                    span,
                    |d| {
                        d.with_note("it rises between the two: for a jump write `x < edge ? 0 : 1`")
                    },
                ));
            }
        }
        self.builtin(Builtin::Smoothstep, vals, span)
    }

    /// The operations of the compiler on an `f32`.
    pub(super) fn rounding(&mut self, i: Intrinsic, x: Val, span: Span) -> R<Val> {
        let f = match i {
            Intrinsic::Sqrt => Builtin::Sqrt,
            Intrinsic::Floor => Builtin::Floor,
            Intrinsic::Ceil => Builtin::Ceil,
            Intrinsic::Trunc => Builtin::Trunc,
            Intrinsic::FAbs => Builtin::Abs,
            _ => {
                // JavaScript's `round`: a half goes up. `floor(x + 0.5)` would round `x + 0.5`.
                let x = self.once(x);
                let down = self.once(runtime(Expr::Builtin(Builtin::Floor, vec![x.e.clone()])));
                let over = two(BinOp::Sub, x.e, down.e.clone());
                let cond = two(BinOp::GtEq, over, float(0.5));
                let up = two(BinOp::Add, down.e.clone(), float(1.0));
                return Ok(runtime(select(cond, up, down.e)));
            }
        };
        self.builtin(f, vec![x], span)
    }
}
