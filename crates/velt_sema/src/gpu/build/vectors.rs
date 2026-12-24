//! The vectors of velt/gpu, `Vec2f`, `Vec3f` and `Vec4f`: structs on the processor, the graphics
//! card's own type there. Their operators and methods are its operators and functions, so the
//! bodies std has for the processor aren't read here.
//!
//! In an array and in a struct a vector is its numbers, as in Velt's memory ([`Ty::Vec`]): it is
//! made the card's own where it is read ([`loaded`]), and numbers where it is written ([`stored`],
//! [`made_of`]).

use velt_common::{std_module, Span};

use super::{Builder, Reported, Val, R};
use crate::defs::DefInfo;
use crate::gpu::ir::{BinOp, Builtin, Expr, Place, Ty, UnOp};
use crate::hir::{self, DefId, TyId, TyKind};

/// `e`, read from memory, as a value of type `ty`.
pub(super) fn loaded(ty: Ty, e: Expr) -> Expr {
    match ty {
        Ty::Vec(n) => Expr::Load(n, Box::new(e)),
        _ => e,
    }
}

/// `v` as it lies in memory.
fn numbers(v: Val) -> Expr {
    match (v.ty, v.e) {
        // As it was read: `out[i] = at[i]`.
        (Ty::Vec(_), Expr::Load(_, e)) => *e,
        (Ty::Vec(n), e) => Expr::Store(n, Box::new(e)),
        (_, e) => e,
    }
}

/// `v` as `place` holds it.
pub(super) fn stored(place: &Place, v: Val) -> Expr {
    match place {
        Place::Elem(..) => numbers(v),
        Place::Var(_) => v.e,
    }
}

/// The struct or vector `ty` with `fields`.
pub(super) fn made_of(ty: Ty, fields: Vec<Val>) -> Val {
    let e = match ty {
        Ty::Struct(s) => Expr::Make(s, fields.into_iter().map(numbers).collect()),
        Ty::Vec(n) => Expr::Vec(n, fields.into_iter().map(|v| v.e).collect()),
        _ => unreachable!("ICE: a number has no fields"),
    };
    Val { e, ty, known: None }
}

impl Builder<'_, '_> {
    /// The type `t` when it is one of velt/gpu's vectors.
    pub(super) fn vector_ty(&mut self, t: TyId) -> Option<Ty> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        let n = self.cx.gpu.vector(*d)?;
        if let Some(a) = self.cx.adt(*d) {
            self.program.vectors.insert(n, a.span);
        }
        Some(Ty::Vec(n))
    }

    /// The name of `d`, a function of one of the vectors' modules, and the parts the vector has:
    /// `splat`, `dot`, `[Symbol.add]`, `vec3f`. The signatures of one with overloads are the same
    /// function.
    fn vector_fn(&self, d: DefId) -> Option<(String, u8)> {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let (module, item) = f.name.rsplit_once("::")?;
        let n = match module {
            std_module!(gpu_vec2f) => 2,
            std_module!(gpu_vec3f) => 3,
            std_module!(gpu_vec4f) => 4,
            _ => return None,
        };
        let name = item.split_once('.').map_or(item, |(_, method)| method);
        let name = crate::overloads::sig_of(name).unwrap_or(name);
        Some((name.to_string(), n))
    }

    /// Does `d` make a vector of its arguments and do nothing else?
    pub(super) fn makes_vector(&self, d: DefId) -> bool {
        self.vector_fn(d)
            .is_some_and(|(name, _)| matches!(name.as_str(), "vec2f" | "vec3f" | "vec4f" | "splat"))
    }

    /// A constant that sema makes for an operand, `v * k` being
    /// `{ const <splat> = Vec3f.splat(k); v[Symbol.mul](<splat>) }`: it is read once, so it is
    /// written there, when nothing can change it before.
    pub(super) fn is_held(&self, name: &str, v: &Val) -> bool {
        let operand = matches!(
            name,
            "<scalar>" | "<splat>" | "<vector>" | "<lhs>" | "<rhs>"
        );
        operand && matches!(v.ty, Ty::Vec(_) | Ty::F32) && self.stays(&v.e) && {
            // An operand of the program's own types keeps the variable it has always had.
            !matches!((name, v.ty), ("<lhs>" | "<rhs>", Ty::F32))
        }
    }

    /// A call of `d`, one of the vectors' functions.
    pub(super) fn vector_call(
        &mut self,
        d: DefId,
        args: &[hir::Expr],
        span: Span,
    ) -> Option<R<Val>> {
        self.vector_fn(d)?;
        Some(match self.values(args.iter()) {
            Ok(vals) => self.vector_of(d, vals, span).unwrap_or(Err(Reported)),
            Err(r) => Err(r),
        })
    }

    /// What `d` gives for the arguments `vals`.
    pub(super) fn vector_of(&mut self, d: DefId, vals: Vec<Val>, span: Span) -> Option<R<Val>> {
        let (name, n) = self.vector_fn(d)?;
        let vector = Ty::Vec(n);
        if self.makes_vector(d) {
            return Some(Ok(made_of(vector, vals)));
        }
        let op = match name.as_str() {
            "[Symbol.add]" => Some(BinOp::Add),
            "[Symbol.sub]" => Some(BinOp::Sub),
            "[Symbol.mul]" => Some(BinOp::Mul),
            "[Symbol.div]" => Some(BinOp::Div),
            _ => None,
        };
        let mut vals = self.at_run_time(vals);
        if let Some(op) = op {
            let [a, b] = <[Val; 2]>::try_from(vals).ok()?;
            let (a, b) = match (one_number(&a.e), one_number(&b.e)) {
                // Beside a vector a number is all parts.
                (Some(x), None) => (x, b.e),
                (None, Some(x)) => (a.e, x),
                _ => (a.e, b.e),
            };
            let e = Expr::Binary(op, Box::new(a), Box::new(b));
            return Some(Ok(value(e, vector)));
        }
        let first = vals.first()?.clone();
        let rest = vals.split_off(1);
        let part = |first, count| value(self.parts(first_of(&vals), first, count), Ty::Vec(count));
        let made = match (name.as_str(), &rest[..]) {
            ("[Symbol.neg]", _) => value(Expr::Unary(UnOp::Neg, Box::new(first.e)), vector),
            ("xy", _) => part(0, 2),
            ("zw", _) => part(2, 2),
            ("xyz", _) => part(0, 3),
            ("pow", [by]) => return Some(self.vector_power(first, by.clone(), n, span)),
            ("clamp", [low, high]) => {
                // The language's own may give the one in the middle where `low` is above `high`.
                let from = Expr::Builtin(Builtin::Max, vec![first.e, splatted(low, n)]);
                value(
                    Expr::Builtin(Builtin::Min, vec![from, splatted(high, n)]),
                    vector,
                )
            }
            ("step", [edge]) => value(
                Expr::Builtin(Builtin::Step, vec![splatted(edge, n), first.e]),
                vector,
            ),
            // `t` may be a number there, too.
            ("mix", [to, t]) => value(
                Expr::Builtin(Builtin::Mix, vec![first.e, to.e.clone(), t.e.clone()]),
                vector,
            ),
            (name, rest) => {
                let (f, ty) = match name {
                    "dot" => (Builtin::Dot, Ty::F32),
                    "length" => (Builtin::Length, Ty::F32),
                    "distance" => (Builtin::Distance, Ty::F32),
                    "cross" => (Builtin::Cross, vector),
                    "normalize" => (Builtin::Normalize, vector),
                    "reflect" => (Builtin::Reflect, vector),
                    "min" => (Builtin::Min, vector),
                    "max" => (Builtin::Max, vector),
                    "abs" => (Builtin::Abs, vector),
                    "floor" => (Builtin::Floor, vector),
                    "fract" => (Builtin::Fract, vector),
                    "sqrt" => (Builtin::Sqrt, vector),
                    "exp" => (Builtin::Exp, vector),
                    _ => unreachable!("ICE: velt/gpu's vectors have no `{name}`"),
                };
                let mut xs = vec![first.e];
                xs.extend(rest.iter().map(|v| splatted(v, n)));
                value(Expr::Builtin(f, xs), ty)
            }
        };
        Some(Ok(made))
    }

    /// Operands made of constants alone are worked out while the program is made, there, and an
    /// overflow is refused: one of them is kept in a variable, which that stops at.
    fn at_run_time(&mut self, mut vals: Vec<Val>) -> Vec<Val> {
        if vals.iter().all(|v| v.e.is_constant()) {
            if let Some(v) = vals.iter_mut().find(|v| matches!(v.ty, Ty::Vec(_))) {
                let at = self.f.out.len();
                self.keep(v, at);
            }
        }
        vals
    }

    /// `v` to the power of `by`, a vector or one number: each part by the rule of `**`.
    fn vector_power(&mut self, v: Val, by: Val, n: u8, span: Span) -> R<Val> {
        let mut both = [v, by];
        for v in &mut both {
            if !v.e.is_short() {
                let at = self.f.out.len();
                self.keep(v, at);
            }
        }
        let [v, by] = both;
        let mut made = vec![];
        for k in 0..n {
            let x = self.part(v.e.clone(), k.into());
            let y = match by.ty {
                Ty::F32 => by.clone(),
                _ => self.part(by.e.clone(), k.into()),
            };
            made.push(self.power(x, y, span)?);
        }
        Ok(made_of(Ty::Vec(n), made))
    }

    /// Part `k` of the vector `base`.
    pub(super) fn part(&self, base: Expr, k: u32) -> Val {
        let e = self.parts(&base, k as u8, 1);
        let known = match &e {
            Expr::Lit(l) => Some(*l),
            Expr::Const(c) => self.program.consts[c.0].values.first().copied(),
            Expr::Var(v) => self.f.known[v.0],
            _ => None,
        };
        Val {
            e,
            ty: Ty::F32,
            known,
        }
    }

    /// `count` parts of the vector `base` from part `first` on.
    fn parts(&self, base: &Expr, first: u8, count: u8) -> Expr {
        let part = |base: &Expr| Expr::Part(Box::new(base.clone()), first, count);
        match base {
            // One number needs no vector.
            Expr::Load(_, numbers) if count == 1 => part(numbers),
            Expr::Vec(n, xs) if !base.has_call() && count == 1 => {
                if let Some(x) = one_number(base) {
                    return x;
                }
                let numbers = xs.iter().all(|x| self.expr_ty(x) == Ty::F32);
                match numbers && xs.len() == usize::from(*n) {
                    true => xs[usize::from(first)].clone(),
                    false => part(base),
                }
            }
            _ => part(base),
        }
    }
}

fn first_of(vals: &[Val]) -> &Expr {
    &vals[0].e
}

fn value(e: Expr, ty: Ty) -> Val {
    Val { e, ty, known: None }
}

/// The number that `e`, a vector, has in all its parts.
fn one_number(e: &Expr) -> Option<Expr> {
    match e {
        Expr::Vec(_, xs) if xs.len() == 1 => Some(xs[0].clone()),
        _ => None,
    }
}

/// `v` as a vector of `n` parts, a number being all of them.
fn splatted(v: &Val, n: u8) -> Expr {
    match v.ty {
        Ty::F32 => Expr::Vec(n, vec![v.e.clone()]),
        _ => v.e.clone(),
    }
}
