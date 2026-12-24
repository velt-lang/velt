//! The vectors and matrices of velt/gpu, `Vec2f` to `Vec4f`, `Mat3f` and `Mat4f`: structs on the processor, the graphics
//! card's own type there. Their operators and methods are its operators and functions, so the
//! bodies std has for the processor aren't read here.
//!
//! In an array and in a struct a vector is its numbers, as in Velt's memory, where the card's own
//! type would lie otherwise ([`Ty::Vec`]): it is made the card's own where it is read
//! ([`loaded`]), and numbers where it is written ([`lying`]).

use velt_common::{std_module, Span};

use super::constant::Value;
use super::math::float;
use super::ops::number_of;
use super::sign::Sign;
use super::{Builder, Reported, Val, R};
use crate::defs::DefInfo;
use crate::gpu::ir::{Array, BinOp, Builtin, Expr, Lit, Place, Ty, UnOp};
use crate::hir::{self, DefId, TyId, TyKind};

/// `e`, read from memory where it lies as its `numbers` or as it is, as a value of type `ty`.
pub(super) fn loaded(ty: Ty, numbers: bool, e: Expr) -> Expr {
    match numbers {
        true => Expr::Load(ty, Box::new(e)),
        false => e,
    }
}

/// `v` as it lies in memory, as its `numbers` or as it is.
fn lying(v: Val, numbers: bool) -> Expr {
    match (numbers, v.e) {
        // As it was read: `out[i] = at[i]`.
        (true, Expr::Load(_, e)) => *e,
        (true, e) => Expr::Store(v.ty, Box::new(e)),
        (false, e) => e,
    }
}

/// Column `k` of `base`, a matrix of `n`.
pub(super) fn column(base: Expr, n: u8, k: u32) -> Val {
    let e = match base {
        Expr::Mat(_, mut columns) if !columns.iter().any(Expr::has_call) => {
            columns.swap_remove(k as usize)
        }
        base => Expr::Column(Box::new(base), k as u8),
    };
    value(e, Ty::Vec(n))
}

impl Builder<'_, '_> {
    /// `e`, an element of an array, as a value of type `ty`.
    pub(super) fn element(&self, ty: Ty, e: Expr) -> Expr {
        let numbers = !is_own(&e) && self.program.in_buffer(ty);
        loaded(ty, numbers, e)
    }

    /// `v` as `place` holds it.
    pub(super) fn stored(&self, place: &Place, v: Val) -> Expr {
        match place {
            Place::Elem(..) => {
                let numbers = self.program.in_buffer(v.ty);
                lying(v, numbers)
            }
            Place::Var(_) | Place::Item(..) => v.e,
        }
    }

    /// The struct, vector or matrix `ty` with `fields`.
    pub(super) fn made_of(&self, ty: Ty, fields: Vec<Val>) -> Val {
        let e = match ty {
            Ty::Struct(s) => {
                let numbers = &self.program.structs[s.0].numbers;
                let held = fields.into_iter().zip(numbers);
                Expr::Make(s, held.map(|(v, numbers)| lying(v, *numbers)).collect())
            }
            Ty::Vec(n) => Expr::Vec(n, fields.into_iter().map(|v| v.e).collect()),
            Ty::Ints(n) => Expr::Ints(n, fields.into_iter().map(|v| v.e).collect()),
            Ty::Bools(n) => Expr::Bools(n, fields.into_iter().map(|v| v.e).collect()),
            Ty::Mat(n) => Expr::Mat(n, fields.into_iter().map(|v| v.e).collect()),
            _ => unreachable!("ICE: a number has no fields"),
        };
        value(e, ty)
    }

    /// The type `t` when it is one of velt/gpu's vectors or matrices.
    pub(super) fn vector_ty(&mut self, t: TyId) -> Option<Ty> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        let gpu = &self.cx.gpu;
        let of = |types: &[(DefId, u8)]| types.iter().find(|t| t.0 == *d).map(|t| t.1);
        let ty = (of(&gpu.vectors).map(Ty::Vec))
            .or_else(|| of(&gpu.ints).map(Ty::Ints))
            .or_else(|| of(&gpu.masks).map(Ty::Bools))
            .or_else(|| of(&gpu.matrices).map(Ty::Mat))?;
        if let Some(a) = self.cx.adt(*d) {
            self.program.vectors.insert(ty, a.span);
        }
        Some(ty)
    }

    /// The name of `d`, a function of one of the vectors' modules, and its type:
    /// `splat`, `dot`, `[Symbol.add]`, `vec3f`. The signatures of one with overloads are the same
    /// function.
    fn vector_fn(&self, d: DefId) -> Option<(String, Ty)> {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let (module, item) = f.name.rsplit_once("::")?;
        let ty = match module {
            std_module!(gpu_vec2f) => Ty::Vec(2),
            std_module!(gpu_vec3f) => Ty::Vec(3),
            std_module!(gpu_vec4f) => Ty::Vec(4),
            std_module!(gpu_vec2i) => Ty::Ints(2),
            std_module!(gpu_vec3i) => Ty::Ints(3),
            std_module!(gpu_vec4i) => Ty::Ints(4),
            std_module!(gpu_vec2b) => Ty::Bools(2),
            std_module!(gpu_vec3b) => Ty::Bools(3),
            std_module!(gpu_vec4b) => Ty::Bools(4),
            std_module!(gpu_mat3f) => Ty::Mat(3),
            std_module!(gpu_mat4f) => Ty::Mat(4),
            _ => return None,
        };
        let name = item.split_once('.').map_or(item, |(_, method)| method);
        let name = crate::overloads::sig_of(name).unwrap_or(name);
        Some((name.to_string(), ty))
    }

    /// Does `d` make a vector or a matrix of its arguments and do nothing else?
    pub(super) fn makes_vector(&self, d: DefId) -> bool {
        self.vector_fn(d).is_some_and(|(name, _)| {
            matches!(
                name.as_str(),
                "vec2i"
                    | "vec3i"
                    | "vec4i"
                    | "vec2f"
                    | "vec3f"
                    | "vec4f"
                    | "splat"
                    | "mat3f"
                    | "mat4f"
                    | "identity"
            )
        })
    }

    /// A constant that sema makes for an operand, `v * k` being
    /// `{ const <splat> = Vec3f.splat(k); v[Symbol.mul](<splat>) }`: it is read once, so it is
    /// written there, when nothing can change it before.
    pub(super) fn is_held(&self, name: &str, v: &Val) -> bool {
        let operand = matches!(
            name,
            "<scalar>" | "<splat>" | "<vector>" | "<lhs>" | "<rhs>"
        );
        operand
            && matches!(
                v.ty,
                Ty::Vec(_) | Ty::Ints(_) | Ty::Mat(_) | Ty::F32 | Ty::I32
            )
            && self.stays(&v.e)
            && {
                // An operand of the program's own types keeps the variable it has always had.
                !matches!((name, v.ty), ("<lhs>" | "<rhs>", Ty::F32 | Ty::I32))
            }
    }

    /// A call of `d`, one of the vectors' functions.
    pub(super) fn vector_call(
        &mut self,
        d: DefId,
        args: &[hir::Expr],
        span: Span,
    ) -> Option<R<Val>> {
        let (name, vector) = self.vector_fn(d)?;
        if let ("component" | "withComponent", Ty::Vec(n) | Ty::Ints(n)) = (name.as_str(), vector) {
            return Some(self.part_by_number(vector, n, args));
        }
        Some(match self.values(args.iter()) {
            Ok(vals) => self.vector_of(d, vals, span).unwrap_or(Err(Reported)),
            Err(r) => Err(r),
        })
    }

    /// `v.component(i)`, and `v.withComponent(i, x)`: the vector `v` of `n` parts, but with `x` for that one. `i` is
    /// brought to the nearest part there is, where it isn't known to be one.
    fn part_by_number(&mut self, ty: Ty, n: u8, args: &[hir::Expr]) -> R<Val> {
        let [v, i, x @ ..] = args else {
            return Err(Reported);
        };
        let mut before = vec![self.expr(v)?];
        for (e, index) in std::iter::once((i, true)).chain(x.iter().map(|x| (x, false))) {
            let at = self.f.out.len();
            let val = match index {
                true => self.index_value(e)?,
                false => self.expr(e)?,
            };
            if self.f.out.len() > at {
                self.keep_before(&mut before, at);
            }
            before.push(val);
        }
        let mut vals = self.at_run_time(before).into_iter();
        let (Some(v), Some(i)) = (vals.next(), vals.next()) else {
            return Err(Reported);
        };
        let last = u32::from(n) - 1;
        let there = self.most(&i.e).is_some_and(|k| k <= last);
        let lit = |k: u32| match i.ty {
            Ty::I32 => Lit::I32(k as i32),
            _ => Lit::U32(k),
        };
        let i = match (there, i.known.and_then(|k| Value::Lit(k).whole())) {
            (_, Some(k)) => Expr::Lit(lit(k
                .clamp(0, last.into())
                .try_into()
                .map_err(|_| Reported)?)),
            (true, None) => i.e,
            (false, None) => {
                let last = Expr::Lit(lit(last));
                let i = match i.ty {
                    Ty::I32 => Expr::Builtin(Builtin::Max, vec![i.e, Expr::Lit(lit(0))]),
                    _ => i.e,
                };
                Expr::Builtin(Builtin::Min, vec![i, last])
            }
        };
        let Some(x) = vals.next() else {
            let part = match i {
                Expr::Lit(Lit::U32(k)) => self.parts(&v.e, k as u8, 1),
                Expr::Lit(Lit::I32(k)) => self.parts(&v.e, k as u8, 1),
                i => Expr::Nth(Box::new([v.e, i])),
            };
            return Ok(value(part, number_of(ty)));
        };
        let i = match i {
            Expr::Lit(Lit::U32(k)) => Expr::Lit(Lit::I32(k as i32)),
            i if self.expr_ty(&i) == Ty::U32 => Expr::Convert(Ty::I32, Box::new(i)),
            i => i,
        };
        let numbers = (0..i32::from(n)).map(|k| Expr::Lit(Lit::I32(k))).collect();
        let (all, own) = (Expr::Ints(n, numbers), Expr::Ints(n, vec![i]));
        let is_it = Expr::Binary(BinOp::Eq, Box::new(all), Box::new(own));
        let x = self.splatted(&x, ty);
        Ok(value(Expr::Select(Box::new([is_it, x, v.e])), ty))
    }

    /// What `d` gives for the arguments `vals`.
    pub(super) fn vector_of(&mut self, d: DefId, vals: Vec<Val>, span: Span) -> Option<R<Val>> {
        let (name, vector) = self.vector_fn(d)?;
        let (Ty::Vec(n) | Ty::Ints(n) | Ty::Bools(n) | Ty::Mat(n)) = vector else {
            return None;
        };
        if name == "identity" {
            let number = |one| Expr::Lit(Lit::F32(if one { 1.0 } else { 0.0 }));
            let column = |k| Expr::Vec(n, (0..n).map(|j| number(j == k)).collect());
            return Some(Ok(value(
                Expr::Mat(n, (0..n).map(column).collect()),
                vector,
            )));
        }
        if self.makes_vector(d) {
            return Some(Ok(self.made_of(vector, vals)));
        }
        let op = match name.as_str() {
            "[Symbol.add]" => Some(BinOp::Add),
            "[Symbol.sub]" => Some(BinOp::Sub),
            // The second is a matrix times a vector, a static method of the vector's.
            "[Symbol.mul]" | "static [Symbol.mul]" => Some(BinOp::Mul),
            "[Symbol.div]" => Some(BinOp::Div),
            "[Symbol.bitAnd]" => Some(BinOp::BitAnd),
            "[Symbol.bitOr]" => Some(BinOp::BitOr),
            "eq" => Some(BinOp::Eq),
            "ne" => Some(BinOp::NotEq),
            "lt" => Some(BinOp::Lt),
            "le" => Some(BinOp::LtEq),
            "gt" => Some(BinOp::Gt),
            "ge" => Some(BinOp::GtEq),
            _ => None,
        };
        let mut vals = self.at_run_time(vals);
        if let Some(op) = op {
            let [a, b] = <[Val; 2]>::try_from(vals).ok()?;
            // A comparison has no form with one number.
            let whole = |v: Val| match (op.compares(), v.ty) {
                (true, Ty::F32 | Ty::I32) => Val {
                    e: self.splatted(&v, vector),
                    ty: vector,
                    known: None,
                },
                _ => v,
            };
            let [a, b] = [whole(a), whole(b)];
            if op == BinOp::Div && self.has_zero(&b.e) {
                return Some(Err(self.division_by_zero(span)));
            }
            // Beside a vector a number is all parts; beside a matrix it would be another product.
            let is_vector = |v: &Val| !matches!(v.ty, Ty::Mat(_));
            let (a, b) = match (self.one_number(&a.e), self.one_number(&b.e)) {
                (Some(x), None) if is_vector(&b) && !op.compares() => (x, b.e),
                (None, Some(x)) if is_vector(&a) && !op.compares() => (a.e, x),
                _ => (a.e, b.e),
            };
            let e = match (op, a) {
                // `transpose(m) * v`, which is `v * m`.
                (BinOp::Mul, Expr::Builtin(Builtin::Transpose, mut m)) if self.is_vector(&b) => {
                    let m = m.pop().unwrap_or_else(|| unreachable!("ICE: it has one"));
                    Expr::Binary(op, Box::new(b), Box::new(m))
                }
                (op, a) => Expr::Binary(op, Box::new(a), Box::new(b)),
            };
            let ty = self.expr_ty(&e);
            return Some(Ok(value(e, ty)));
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
            ("not", _) => value(Expr::Unary(UnOp::Not, Box::new(first.e)), vector),
            ("select", [a, b]) => value(
                Expr::Select(Box::new([first.e, a.e.clone(), b.e.clone()])),
                vector,
            ),
            ("clamp", [low, high]) => {
                let low = value(self.splatted(low, vector), vector);
                let high = value(self.splatted(high, vector), vector);
                let e = match self.crossed(&low, &high, n) {
                    true => {
                        let from = Expr::Builtin(Builtin::Max, vec![first.e, low.e]);
                        Expr::Builtin(Builtin::Min, vec![from, high.e])
                    }
                    false => Expr::Builtin(Builtin::Clamp, vec![first.e, low.e, high.e]),
                };
                value(e, vector)
            }
            ("step", [edge]) => value(
                Expr::Builtin(Builtin::Step, vec![self.splatted(edge, vector), first.e]),
                vector,
            ),
            ("smoothstep", [low, high]) => {
                let [low, high] = [low, high].map(|v| self.splatted(v, vector));
                let known = |e: &Expr, k: u8| self.part(e.clone(), k.into()).known;
                if (0..n).any(|k| known(&low, k).is_some() && known(&low, k) == known(&high, k)) {
                    return Some(Err(self.no_step(span)));
                }
                value(
                    Expr::Builtin(Builtin::Smoothstep, vec![low, high, first.e]),
                    vector,
                )
            }
            ("refract", [normal, eta]) => value(
                Expr::Builtin(
                    Builtin::Refract,
                    vec![first.e, normal.e.clone(), eta.e.clone()],
                ),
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
                    "exp2" => (Builtin::Exp2, vector),
                    "sin" => (Builtin::Sin, vector),
                    "cos" => (Builtin::Cos, vector),
                    "ceil" => (Builtin::Ceil, vector),
                    "trunc" => (Builtin::Trunc, vector),
                    "roundEven" => (Builtin::RoundEven, vector),
                    "inverseSqrt" => (Builtin::InverseSqrt, vector),
                    "any" => (Builtin::Any, Ty::Bool),
                    "all" => (Builtin::All, Ty::Bool),
                    "transpose" => (Builtin::Transpose, vector),
                    _ => unreachable!("ICE: velt/gpu's vectors have no `{name}`"),
                };
                let mut xs = vec![first.e];
                xs.extend(rest.iter().map(|v| self.splatted(v, vector)));
                value(Expr::Builtin(f, xs), ty)
            }
        };
        Some(Ok(made))
    }

    /// Operands made of constants alone are worked out while the program is made, there, and an
    /// overflow is refused: one of them is kept in a variable, which that stops at.
    fn at_run_time(&mut self, mut vals: Vec<Val>) -> Vec<Val> {
        if vals.iter().all(|v| v.e.is_constant()) {
            if let Some(v) = vals
                .iter_mut()
                .find(|v| matches!(v.ty, Ty::Vec(_) | Ty::Ints(_) | Ty::Mat(_)))
            {
                let at = self.f.out.len();
                self.keep(v, at);
            }
        }
        vals
    }

    fn is_vector(&self, e: &Expr) -> bool {
        matches!(self.expr_ty(e), Ty::Vec(_))
    }

    /// `v` to the power of `by`, a vector or one number: each part by the rule of `**`.
    fn vector_power(&mut self, v: Val, by: Val, n: u8, span: Span) -> R<Val> {
        let one = match by.ty {
            Ty::F32 => by.known,
            _ => self.one_number(&by.e).and_then(|x| self.known_of(&x)),
        };
        // `power`'s rules, where one function does for all parts.
        let (base, up) = (self.sign(&v.e), self.sign(&by.e));
        let whole = match one {
            Some(Lit::F32(0.0)) => return Ok(value(Expr::Vec(n, vec![float(1.0)]), v.ty)),
            Some(Lit::F32(1.0)) => return Ok(v),
            Some(Lit::F32(2.0)) => {
                let mut v = v;
                if !v.e.is_short() {
                    let at = self.f.out.len();
                    self.keep(&mut v, at);
                }
                let square = Expr::Binary(BinOp::Mul, Box::new(v.e.clone()), Box::new(v.e));
                return Ok(value(square, v.ty));
            }
            Some(Lit::F32(k)) if k.fract() != 0.0 || base != Sign::Any => Some(v.e.clone()),
            Some(Lit::F32(k)) if k % 2.0 == 0.0 => {
                Some(Expr::Builtin(Builtin::Abs, vec![v.e.clone()]))
            }
            None if base == Sign::Above || base == Sign::NotBelow && up == Sign::Above => {
                Some(v.e.clone())
            }
            _ => None,
        };
        if let Some(x) = whole {
            let by = self.splatted(&by, v.ty);
            return Ok(value(Expr::Builtin(Builtin::Pow, vec![x, by]), v.ty));
        }
        let mut both = [v, by];
        for v in &mut both {
            if !v.e.is_short() {
                let at = self.f.out.len();
                self.keep(v, at);
            }
        }
        let [v, by] = both;
        let pow = |x: Expr| Expr::Builtin(Builtin::Pow, vec![x, self.splatted(&by, v.ty)]);
        let all = |k: f32| Expr::Vec(n, vec![float(k)]);
        let two = |op, a: &Expr, b| Expr::Binary(op, Box::new(a.clone()), Box::new(b));
        let select = |cond, then, els| Ok(value(Expr::Select(Box::new([cond, then, els])), v.ty));
        match one {
            // An odd one: the power has the sign of its base.
            Some(_) => {
                let abs = Expr::Builtin(Builtin::Abs, vec![v.e.clone()]);
                let mut p = value(pow(abs), v.ty);
                let below = two(BinOp::Lt, &v.e, all(0.0));
                let at = self.f.out.len();
                self.keep(&mut p, at);
                let minus = Expr::Unary(UnOp::Neg, Box::new(p.e.clone()));
                return Ok(value(Expr::Select(Box::new([below, minus, p.e])), v.ty));
            }
            None if base == Sign::NotBelow => {
                let none = match by.ty {
                    Ty::F32 => two(BinOp::Eq, &by.e, float(0.0)),
                    _ => two(BinOp::Eq, &by.e, all(0.0)),
                };
                return select(none, all(1.0), pow(v.e.clone()));
            }
            None => {}
        }
        let mut made = vec![];
        for k in 0..n {
            let x = self.part(v.e.clone(), k.into());
            let y = match by.ty {
                Ty::F32 => by.clone(),
                _ => self.part(by.e.clone(), k.into()),
            };
            made.push(self.power(x, y, span)?);
        }
        Ok(self.made_of(Ty::Vec(n), made))
    }

    /// Part `k` of the vector `base`.
    pub(super) fn part(&self, base: Expr, k: u32) -> Val {
        let e = self.parts(&base, k as u8, 1);
        let (ty, known) = (self.expr_ty(&e), self.known_of(&e));
        Val { e, ty, known }
    }

    /// What `e`, a number, is by what is known while compiling.
    fn known_of(&self, e: &Expr) -> Option<Lit> {
        match e {
            Expr::Lit(l) => Some(*l),
            Expr::Const(c) => self.program.consts[c.0].values.first().copied(),
            Expr::Var(v) => self.f.known[v.0],
            _ => None,
        }
    }

    /// `count` parts of the vector `base` from part `first` on.
    fn parts(&self, base: &Expr, first: u8, count: u8) -> Expr {
        let part = |base: &Expr| Expr::Part(Box::new(base.clone()), first, count);
        match base {
            // One number needs no vector.
            Expr::Load(_, numbers) if count == 1 => part(numbers),
            Expr::Vec(n, xs) | Expr::Ints(n, xs) if !base.has_call() && count == 1 => {
                if let Some(x) = self.one_number(base) {
                    return x;
                }
                let numbers = !xs.iter().any(|x| self.expr_ty(x).has_fields());
                match numbers && xs.len() == usize::from(*n) {
                    true => xs[usize::from(first)].clone(),
                    false => part(base),
                }
            }
            _ => part(base),
        }
    }

    /// `e`, of literals, with the numbers of what it holds written out ([`Expr::Held`]): a constant of
    /// the module calls nothing.
    pub(super) fn held(&self, e: Expr) -> Expr {
        let each = |xs: Vec<Expr>| xs.into_iter().map(|x| self.held(x)).collect();
        match e {
            Expr::Make(s, xs) => Expr::Make(s, each(xs)),
            Expr::Store(ty, e) => match (ty, *e) {
                (Ty::Vec(n) | Ty::Ints(n), e) => {
                    Expr::Held(ty, (0..n).map(|k| self.parts(&e, k, 1)).collect())
                }
                (Ty::Mat(n), Expr::Mat(_, columns)) => {
                    let numbers = |c| self.held(Expr::Store(Ty::Vec(n), Box::new(c)));
                    Expr::Held(ty, columns.into_iter().map(numbers).collect())
                }
                (Ty::Struct(s), Expr::Make(_, xs)) => {
                    let s = &self.program.structs[s.0];
                    let fields = xs.into_iter().zip(&s.fields).zip(&s.numbers);
                    let numbers = fields.map(|((x, (_, t)), numbers)| {
                        // One that is its numbers in both is so already.
                        match self.program.has_numbers(*t) && !numbers {
                            true => self.held(Expr::Store(*t, Box::new(x))),
                            false => self.held(x),
                        }
                    });
                    Expr::Held(ty, numbers.collect())
                }
                (ty, e) => Expr::Store(ty, Box::new(e)),
            },
            e => e,
        }
    }

    /// The number that `e`, a vector, has in all its parts; none for one made of another vector,
    /// `vec2f(at)`.
    fn one_number(&self, e: &Expr) -> Option<Expr> {
        match e {
            Expr::Vec(_, xs) | Expr::Ints(_, xs) if xs.len() == 1 => {
                Some(xs[0].clone()).filter(|x| !self.expr_ty(x).has_fields())
            }
            _ => None,
        }
    }

    /// `v` as the vector `ty`, a number being all its parts.
    fn splatted(&self, v: &Val, ty: Ty) -> Expr {
        match (v.ty, ty) {
            (Ty::F32, Ty::Vec(n)) => Expr::Vec(n, vec![v.e.clone()]),
            (Ty::I32, Ty::Ints(n)) => Expr::Ints(n, vec![v.e.clone()]),
            _ => v.e.clone(),
        }
    }

    /// Is a part of `e`, a vector of whole numbers, 0 by what is known while compiling?
    fn has_zero(&self, e: &Expr) -> bool {
        let zero = |x: &Expr| self.known_of(x) == Some(Lit::I32(0));
        matches!(e, Expr::Ints(_, xs) if xs.iter().any(zero))
    }
}

/// Is it an element of a table or of an array the function made, which lie in no memory of Velt's?
fn is_own(e: &Expr) -> bool {
    matches!(e, Expr::Elem(Array::Local(_) | Array::Const(_), _))
}

fn first_of(vals: &[Val]) -> &Expr {
    &vals[0].e
}

fn value(e: Expr, ty: Ty) -> Val {
    Val { e, ty, known: None }
}
