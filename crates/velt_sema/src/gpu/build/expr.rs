//! Expressions. What has an effect, or may only be evaluated sometimes and holds a call, becomes
//! statements in front ([`Builder::emit`]); what was evaluated before them and may change by them
//! is kept in a variable first, so the order stays JavaScript's.

use velt_common::{Diagnostic, Span};

use super::constant::{plain_op, un_op, Value};
use super::shared::Does;
use super::written::with_note;
use super::{Builder, Reported, Slot, Val, R};
use crate::ctx::{Ctx, Item};
use crate::gpu::ir::{Array, BinOp, Expr, Lit, Place, StmtKind, Ty, UnOp};
use crate::hir::{self, Callee, ExprKind as H, FloatTy, IntTy, Intrinsic, LogicOp, TyKind};

impl Builder<'_, '_> {
    pub(super) fn expr(&mut self, e: &hir::Expr) -> R<Val> {
        let span = e.span;
        match &e.kind {
            H::Lit(_) => match self.value(e) {
                Some(Value::Lit(l)) => self.lit(l, span),
                _ => Err(self.refuse_value(e)),
            },
            H::Local(l, _) => self.local(*l, e),
            H::Global(d) if self.plain_ty(e.ty).is_some_and(Ty::has_fields) => {
                self.constant_struct(*d, span)
            }
            H::Global(d) => {
                if self.plain_ty(e.ty).is_none() && self.is_array(e.ty) {
                    return Err(self.whole_array(span));
                }
                let c = self.constant(*d, span)?;
                let def = &self.program.consts[c.0];
                Ok(Val {
                    e: Expr::Const(c),
                    ty: def.ty,
                    known: def.values.first().copied(),
                })
            }
            H::Unary { op, expr } => {
                let x = self.expr(expr)?;
                self.unary(un_op(*op), x, span)
            }
            H::Binary { op, lhs, rhs } => self.two(*op, lhs, rhs, span),
            H::Logical { op, lhs, rhs } => self.logical(*op, lhs, rhs, span),
            H::Cast(x) => self.cast(x, e),
            H::Upcast(x) => self.expr(x),
            H::If { cond, then, els } => self.choice(cond, then, els, e),
            H::Block(b) => {
                for s in &b.stmts {
                    self.stmt(s)?;
                }
                match &b.value {
                    Some(v) => self.expr(v),
                    None => Err(Reported),
                }
            }
            H::Index { base, index, .. } => {
                let array = self.array(base)?;
                let index = self.index(array, index)?;
                let ty = self.ty(e.ty, "reads an element that", span)?;
                self.touch(array, &index.e, Does::Read, span);
                // A table's element at a constant index is a constant there, too.
                let known = match (array, index.known.and_then(|n| Value::Lit(n).whole())) {
                    (Array::Const(c), Some(n)) => {
                        let values = &self.program.consts[c.0].values;
                        usize::try_from(n).ok().and_then(|n| values.get(n).copied())
                    }
                    _ => None,
                };
                Ok(Val {
                    e: self.element(ty, Expr::Elem(array, Box::new(index.e))),
                    ty,
                    known,
                })
            }
            // `{ ...p, x: 1 }` reads the other fields from a variable that holds `p`.
            H::AdtLit { fields, .. } if !e.finished_later() => self.make_struct(fields, e),
            H::Field { base, index, .. } => self.field(base, *index, e),
            H::Call { callee, args } => self.call(callee, args, e),
            _ => Err(self.refuse_value(e)),
        }
    }

    fn local(&mut self, l: hir::LocalId, e: &hir::Expr) -> R<Val> {
        if let Some(v) = self.f.held.get(&l) {
            return Ok(v.clone());
        }
        match self.f.slots.get(&l) {
            Some(Slot::Var(_)) if self.wide_var(l).is_some() => Err(self.refuse_value(e)),
            Some(Slot::Var(v)) => {
                let var = &self.f.vars[v.0];
                Ok(Val {
                    e: Expr::Var(*v),
                    ty: var.ty,
                    known: self.f.known[v.0],
                })
            }
            Some(Slot::Array(_)) if self.handle(e.ty).is_some() => Err(self.refuse_with(
                "gives a texture or sampler away",
                e.span,
                |d| d.with_note("there a texture is read (`t.load(at, 0)`) and either is passed to a function, nothing else"),
            )),
            Some(Slot::Array(Array::Local(v))) => {
                let v = *v;
                Err(self.own_array_used(v, "uses", " as a whole", e.span))
            }
            Some(Slot::Array(_)) => Err(self.whole_array(e.span)),
            Some(Slot::Bad) => Err(Reported),
            // Captured by a nested function, whose making was told.
            None => Err(self.refuse_value(e)),
        }
    }

    /// Does `e` read a variable whose declaration was an error? Then that is the error.
    pub(super) fn uses_bad(&self, e: &hir::Expr) -> bool {
        struct Locals<'s>(&'s rustc_hash::FxHashMap<hir::LocalId, Slot>, bool);
        impl crate::visit_ref::Visit for Locals<'_> {
            fn local(&mut self, l: hir::LocalId) {
                self.1 |= matches!(self.0.get(&l), Some(Slot::Bad));
            }
        }
        let mut v = Locals(&self.f.slots, false);
        crate::visit_ref::expr(e, &mut v);
        v.1
    }

    fn is_number(&self, t: hir::TyId) -> bool {
        matches!(
            self.cx.ty.kind(t),
            TyKind::Float(FloatTy::F64) | TyKind::Int(_)
        )
    }

    fn whole_array(&mut self, span: Span) -> Reported {
        self.refuse_with("uses an array as a whole", span, |d| {
            d.with_note("there an array is indexed, asked for its `length` or passed to a function, nothing else")
        })
    }

    fn two(&mut self, op: hir::BinOp, lhs: &hir::Expr, rhs: &hir::Expr, span: Span) -> R<Val> {
        let plain = plain_op(op).filter(|o| o.compares());
        if let Some(op) = plain {
            // `i < xs.length` compares as `number`s; whole numbers compare the same as they are.
            if self.plain_ty(lhs.ty).is_none() {
                return self.wide_compare(op, lhs, rhs, span);
            }
        }
        let [a, b] = self.operands([lhs, rhs])?;
        self.binary(op, a, b, span)
    }

    /// The values of `es`, evaluated in order.
    pub(super) fn operands<const N: usize>(&mut self, es: [&hir::Expr; N]) -> R<[Val; N]> {
        let vals = self.values(es.into_iter())?;
        vals.try_into().map_err(|_| Reported)
    }

    pub(super) fn values<'e>(&mut self, es: impl Iterator<Item = &'e hir::Expr>) -> R<Vec<Val>> {
        let mut vals: Vec<Val> = vec![];
        for e in es {
            let at = self.f.out.len();
            let v = self.expr(e)?;
            if self.f.out.len() > at {
                self.keep_before(&mut vals, at);
            }
            vals.push(v);
        }
        Ok(vals)
    }

    /// `a op b` on types the graphics card lacks: fine where both are whole numbers it has.
    fn wide_compare(&mut self, op: BinOp, lhs: &hir::Expr, rhs: &hir::Expr, span: Span) -> R<Val> {
        let (a, b) = (self.value(lhs), self.value(rhs));
        let (whole_a, whole_b) = (a.and_then(Value::whole), b.and_then(Value::whole));
        let at = self.f.out.len();
        let (a, b) = match (whole_a, whole_b) {
            (None, None) => {
                let mut a = [self.whole(lhs)?];
                let after = self.f.out.len();
                let b = self.whole(rhs)?;
                if self.f.out.len() > after {
                    self.keep_before(&mut a, at);
                }
                let [a] = a;
                (a, b)
            }
            (Some(n), None) => {
                let b = self.whole(rhs)?;
                let Some(l) = Self::whole_beside(n, b.ty) else {
                    return Err(self.refuse_value(lhs));
                };
                (self.lit(l, lhs.span)?, b)
            }
            (None, Some(n)) => {
                let a = self.whole(lhs)?;
                let Some(l) = Self::whole_beside(n, a.ty) else {
                    return Err(self.refuse_value(rhs));
                };
                let l = self.lit(l, rhs.span)?;
                (a, l)
            }
            (Some(_), Some(_)) => return Err(self.refuse_value(lhs)),
        };
        self.compare_whole(op, a, b, span)
    }

    /// `e`, of a type the graphics card lacks, when it is only a wider form of a whole number it
    /// has: `i as number`, `xs.length`, the variable of the loop the runs are made of.
    pub(super) fn whole(&mut self, e: &hir::Expr) -> R<Val> {
        if let Some(v) = self.wide_run(e) {
            return Ok(v);
        }
        match &e.kind {
            H::Cast(x) if keeps_whole(self.cx, e.ty) => {
                let v = match self.plain_ty(x.ty) {
                    Some(t) if t.is_int() => self.expr(x)?,
                    Some(_) => return Err(self.refuse_value(e)),
                    None => self.whole(x)?,
                };
                // Below 0 it is a very large number there.
                let unsigned = matches!(
                    self.cx.ty.kind(e.ty),
                    TyKind::Int(IntTy::U64 | IntTy::USize)
                );
                match unsigned && v.ty == Ty::I32 {
                    true => Err(self.refuse_value(e)),
                    false => Ok(v),
                }
            }
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayLen),
                args,
            } => self.length(args, e.span),
            // An index sema keeps in a variable of its own (`Builder::declare`).
            H::Local(l, _) => self.local(*l, e),
            _ => Err(self.refuse_value(e)),
        }
    }

    /// The low 32 bits of `e`, a `number` made of a whole number, as an integer: what JavaScript's
    /// operators on 32 bits and a store into an integer array take (`ns[i] <<= 1`).
    pub(super) fn low_bits(&mut self, e: &hir::Expr) -> R<Val> {
        if let Some(n) = self.value(e).and_then(Value::whole) {
            return self.lit(Lit::U32(n as u32), e.span);
        }
        match &e.kind {
            H::Cast(x) if self.plain_ty(x.ty).is_some_and(Ty::is_int) => self.expr(x),
            _ => Err(self.refuse_value(e)),
        }
    }

    fn length(&mut self, args: &[hir::Expr], span: Span) -> R<Val> {
        let [xs] = args else {
            return Err(Reported);
        };
        match self.array(xs)? {
            Array::Buffer(b) => Ok(Val {
                e: Expr::Len(b),
                ty: Ty::U32,
                known: None,
            }),
            Array::Const(c) => {
                let n = self.program.consts[c.0].len();
                self.lit(Lit::U32(n as u32), span)
            }
            Array::Local(v) => self.lit(Lit::U32(self.f.vars[v.0].len.unwrap_or(0)), span),
        }
    }

    fn cast(&mut self, x: &hir::Expr, e: &hir::Expr) -> R<Val> {
        let Some(ty) = self.plain_ty(e.ty) else {
            return Err(self.refuse_value(e));
        };
        if self.plain_ty(x.ty).is_none() {
            // `1024 as f32`: the `f64` is gone when the program runs.
            if let Some(l) = self.value(x).and_then(|v| v.to(ty)) {
                return self.lit(l, e.span);
            }
            if ty == Ty::F32 {
                if let Some(v) = self.math_cast(x, e.span) {
                    return v;
                }
            }
            // As an `i32` a `number` from 2^31 on is the largest one, and a `u32` below 0. No buffer
            // has 2^30 elements of 4 bytes, so `i + 2^30` stays under it.
            let run = self.wide_run(x);
            let small = |e: &Expr| {
                let line = self.line(e).map(|l| l.plus);
                line.or_else(|| self.most(e)).is_some_and(|n| n <= 1 << 30)
            };
            let fits = |n: &Val| ty != Ty::I32 || small(&n.e);
            if let Some(n) = run.filter(fits) {
                return self.convert(ty, n, e.span);
            }
            // `xs.length as u32`. No other: a wider number may have more bits than it keeps.
            let mut inner = x;
            while let H::Cast(i) = &inner.kind {
                if !keeps_whole(self.cx, inner.ty) {
                    break;
                }
                inner = i;
            }
            if let H::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayLen),
                ..
            } = &inner.kind
            {
                let n = self.whole(inner)?;
                return self.convert(ty, n, e.span);
            }
        }
        let x = self.expr(x)?;
        self.convert(ty, x, e.span)
    }

    fn logical(&mut self, op: LogicOp, lhs: &hir::Expr, rhs: &hir::Expr, span: Span) -> R<Val> {
        let a = self.expr(lhs)?;
        let (made, b) = self.apart(|s| s.expr(rhs))?;
        if made.is_empty() && !b.e.has_call() {
            // A test that always says the same leaves the other one: that of an element's bounds.
            if a.known == Some(Lit::Bool(op == LogicOp::And)) {
                return Ok(b);
            }
            let op = match op {
                LogicOp::And => BinOp::And,
                LogicOp::Or => BinOp::Or,
            };
            return self.plain_binary(op, a, b, span);
        }
        // `t = a; if (t) { …; t = b; }`
        let t = self.var("", Ty::Bool, true, None);
        self.emit(StmtKind::Let(t, Some(a.e)));
        let (then, ()) = self.apart(|s| {
            s.f.out = made;
            s.emit(StmtKind::Assign(Place::Var(t), None, b.e));
            Ok(())
        })?;
        let cond = match op {
            LogicOp::And => Expr::Var(t),
            LogicOp::Or => Expr::Unary(UnOp::Not, Box::new(Expr::Var(t))),
        };
        self.emit(StmtKind::If(cond, then, vec![]));
        Ok(Val {
            e: Expr::Var(t),
            ty: Ty::Bool,
            known: None,
        })
    }

    fn choice(
        &mut self,
        cond: &hir::Expr,
        then: &hir::Expr,
        els: &hir::Expr,
        e: &hir::Expr,
    ) -> R<Val> {
        let ty = self.ty(e.ty, "chooses a value that", e.span)?;
        let cond = self.expr(cond)?;
        let (made_a, a) = self.apart(|s| s.expr(then))?;
        let (made_b, b) = self.apart(|s| s.expr(els))?;
        // `select` is for numbers, `bool`s and vectors.
        let plain = !matches!(ty, Ty::Struct(_) | Ty::Mat(_)) && !a.e.has_call() && !b.e.has_call();
        if plain && made_a.is_empty() && made_b.is_empty() {
            let known = match cond.known {
                Some(Lit::Bool(c)) => (a.known.zip(b.known)).map(|(a, b)| if c { a } else { b }),
                _ => None,
            };
            return Ok(Val {
                e: Expr::Select(Box::new([cond.e, a.e, b.e])),
                ty,
                known,
            });
        }
        let t = self.var("", ty, true, None);
        self.emit(StmtKind::Let(t, None));
        let mut side = |made, v: Val| {
            self.apart(|s| {
                s.f.out = made;
                s.emit(StmtKind::Assign(Place::Var(t), None, v.e));
                Ok(())
            })
        };
        let (then, ()) = side(made_a, a)?;
        let (els, ()) = side(made_b, b)?;
        self.emit(StmtKind::If(cond.e, then, els));
        Ok(Val {
            e: Expr::Var(t),
            ty,
            known: None,
        })
    }

    /// The array `e` stands for.
    pub(super) fn array(&mut self, e: &hir::Expr) -> R<Array> {
        match &e.kind {
            H::Local(l, _) => match self.f.slots.get(l) {
                Some(Slot::Array(a)) => Ok(*a),
                Some(Slot::Bad) => Err(Reported),
                _ => Err(self.refuse_value(e)),
            },
            H::Global(d) => Ok(Array::Const(self.constant(*d, e.span)?)),
            // The same array as one that is only read.
            H::Upcast(x) => self.array(x),
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone),
                args,
            } if args.len() == 1 && self.is_bound(e.ty) => self.array(&args[0]),
            _ if self.handle(e.ty).is_some() && !self.uses_bad(e) => Err(self.no_parameter(e.span)),
            _ => Err(self.refuse_value(e)),
        }
    }

    /// The index `e` into `array`.
    pub(super) fn index(&mut self, array: Array, e: &hir::Expr) -> R<Val> {
        let v = self.index_value(e)?;
        if !v.ty.is_int() {
            return Err(self.refuse("indexes an array with no whole number", e.span));
        }
        match v.known.and_then(|l| Value::Lit(l).whole()) {
            Some(n) => self.known_index(array, n, e.span),
            None => Ok(v),
        }
    }

    /// The whole number an index is, whatever type it passes through.
    pub(super) fn index_value(&mut self, e: &hir::Expr) -> R<Val> {
        // A `number` as an index goes through std's check that it is whole.
        if let H::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        {
            if let ([x], true) = (&args[..], self.is_float_index(*d)) {
                return self.index_value(x);
            }
        }
        if let Some(v) = self.wide_index(e) {
            return Ok(v);
        }
        // As a `usize` a number below 0 is outside every array, as it is itself.
        let e = match &e.kind {
            H::Cast(x) if matches!(self.cx.ty.kind(e.ty), TyKind::Int(IntTy::USize)) => x,
            _ => e,
        };
        if self.plain_ty(e.ty).is_some() {
            return self.expr(e);
        }
        match self.value(e).and_then(Value::whole) {
            Some(n) => match i32::try_from(n) {
                Ok(n) if n < 0 => self.lit(Lit::I32(n), e.span),
                _ => match u32::try_from(n) {
                    Ok(n) => self.lit(Lit::U32(n), e.span),
                    Err(_) => Err(self.no_index(n, e.span)),
                },
            },
            None => self.whole(e),
        }
    }

    fn no_index(&mut self, n: i128, span: Span) -> Reported {
        self.tell(Diagnostic::error(
            format!("no array has an index {n}"),
            span,
        ))
    }

    fn is_float_index(&self, d: hir::DefId) -> bool {
        matches!(self.cx.std_def(velt_common::std_hook!(float_index)), Some(Item::Def(f)) if f == d)
    }

    /// The index `n`, which is an error where `array` has no such element.
    fn known_index(&mut self, array: Array, n: i128, span: Span) -> R<Val> {
        let len = match array {
            Array::Const(c) => self.program.consts[c.0].len() as i128,
            Array::Local(v) => self.f.vars[v.0].len.unwrap_or(0).into(),
            // An index of 32 bits reaches no further.
            Array::Buffer(_) => 1 << 32,
        };
        if n < 0 || n >= len {
            let name = match array {
                Array::Const(c) => &self.program.consts[c.0].name,
                Array::Local(v) => &self.f.vars[v.0].name,
                Array::Buffer(_) => return Err(self.no_index(n, span)),
            };
            let msg = format!("index {n} is outside `{name}`, which has {len} elements");
            return Err(self.tell(Diagnostic::error(msg, span)));
        }
        self.lit(Lit::U32(n as u32), span)
    }

    /// `e` has no value a graphics card knows: the error says what it does.
    pub(super) fn refuse_value(&mut self, e: &hir::Expr) -> Reported {
        if self.uses_bad(e) {
            return Reported;
        }
        let t = self.sub(e.ty);
        let is_f64 = matches!(
            self.cx.ty.kind(t),
            TyKind::Float(FloatTy::F64) | TyKind::Literal(hir::LitValue::Float(FloatTy::F64, _))
        );
        let does = match &e.kind {
            _ if matches!(self.cx.ty.kind(t), TyKind::Error) => return Reported,
            H::Throw(_) => {
                return self.refuse_with("throws", e.span, |d| {
                    d.with_note("nothing there can catch it: return a value that says so")
                })
            }
            H::Await(_) => "waits for a promise",
            H::Closure(_) | H::FnRef(..) => "makes a function value",
            H::ArrayLit(_) | H::ConstArray(_) => return self.array_made(e),
            H::Tuple(_) => "makes a tuple",
            H::AdtLit { .. } | H::New { .. } => {
                if let (H::New { .. }, Some(told)) = (&e.kind, self.refuse_written(e)) {
                    return told;
                }
                let note = self.type_note(t);
                return self.refuse_with("makes an object", e.span, |d| with_note(d, note));
            }
            H::Field { .. } if self.changing_constant(e).is_some() => {
                let (name, at) = self.changing_constant(e).unwrap_or_default();
                let does = format!("reads a field of `{name}`, an object that may change");
                return self.refuse_with(&does, e.span, |d| {
                    d.with_label(at, "it holds an array, or the program does more with it than read its fields")
                        .with_note(format!("make `{name}` a `struct`, or its field a constant"))
                });
            }
            H::Field { base, .. } => {
                let note = self.type_note(base.ty);
                return self.refuse_with("reads a property of an object", e.span, |d| {
                    with_note(d, note)
                });
            }
            H::If { .. } if self.is_array(t) => {
                return self.refuse_with("chooses between arrays", e.span, |d| {
                    d.with_note("which array a line reads must be known while compiling: choose between the elements")
                })
            }
            _ if self.is_number(t) && self.uses_wide_run(e) => return self.wide_run_used(e),
            _ if is_f64 && reads_length(e) => {
                return self.refuse_with("calculates with an array's `length`, a `number`", e.span, |d| {
                    d.with_note("write `xs.length as u32`")
                })
            }
            H::Call { callee, .. } => match callee {
                _ if matches!(self.cx.ty.kind(t), TyKind::Str) => "makes a string",
                _ => match self.refuse_written(e) {
                    Some(told) => return told,
                    None if is_f64 => "uses an `f64`",
                    None => "calls something only the processor has",
                },
            },
            _ if is_f64 => {
                // `xs.indexOf(x)` is a call of std's, converted.
                if let (H::Cast(_), true) = (&e.kind, self.gives_number(e)) {
                    if let Some(told) = self.refuse_written(e) {
                        return told;
                    }
                }
                return self.refuse_with("uses an `f64`", e.span, |d| {
                    d.with_note(
                        "a graphics card has `f32`: a `number` is an `f64`, `x as f32` converts it",
                    )
                })
            }
            _ => {
                // What std or the check of types made of a call: `x.at(0)` is no call any more.
                if let Some(told) = self.refuse_written(e) {
                    return told;
                }
                if matches!(e.kind, H::Match { .. }) {
                    return self.refuse("uses a `match` as a value", e.span);
                }
                let what = self.type_text(t).replacen("is ", "uses ", 1);
                let what = what.replace("uses of type", "uses a value of type");
                let note = self.type_note(t);
                return self.refuse_with(&what, e.span, |d| with_note(d, note));
            }
        };
        self.refuse(does, e.span)
    }
}

/// Does `t` hold every whole number from 0 below 2^31, the most elements an array has? A small
/// integer cuts it off: `(xs.length as u8) as u32` isn't the length.
pub(super) fn keeps_whole(cx: &Ctx, t: hir::TyId) -> bool {
    matches!(
        cx.ty.kind(t),
        TyKind::Float(FloatTy::F64)
            | TyKind::Int(
                IntTy::I32 | IntTy::U32 | IntTy::I64 | IntTy::U64 | IntTy::ISize | IntTy::USize
            )
    )
}

/// Is an array's `length` part of `e`?
fn reads_length(e: &hir::Expr) -> bool {
    struct Length(bool);
    impl crate::visit_ref::Visit for Length {
        fn expr(&mut self, e: &hir::Expr) {
            self.0 |= matches!(
                &e.kind,
                H::Call {
                    callee: Callee::Intrinsic(Intrinsic::ArrayLen),
                    ..
                }
            );
        }
    }
    let mut v = Length(false);
    crate::visit_ref::expr(e, &mut v);
    v.0
}
