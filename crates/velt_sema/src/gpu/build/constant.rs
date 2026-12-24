//! Constants: the module's, and expressions made of them, which are evaluated here whatever
//! their type (`1024 as f32` holds an `f64`, but only while compiling).

use velt_common::{Diagnostic, Span};

use super::{Builder, Reported, Val, R};
use crate::defs::DefInfo;
use crate::gpu::fold;
use crate::gpu::ir::{self, BinOp, ConstId, Expr, Lit, Ty, UnOp};
use crate::hir::{self, DefId, ExprKind as H, FloatTy, IntTy, TyKind};

/// The most elements WGSL takes in an array that is written out.
const MOST_ELEMENTS: usize = 2047;

/// The value of an expression of constants.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Value {
    Lit(Lit),
    /// An integer of a type the graphics card lacks, such as an index's.
    Wide(i128),
    F64(f64),
}

impl Value {
    pub(super) fn to(self, ty: Ty) -> Option<Lit> {
        match (self, ty) {
            (Value::Lit(l), _) => Some(fold::convert(ty, l)?.value),
            (Value::Wide(n), Ty::I32) => Some(Lit::I32(n as i32)),
            (Value::Wide(n), Ty::U32) => Some(Lit::U32(n as u32)),
            (Value::Wide(n), Ty::F32) => Some(Lit::F32(n as f32)),
            (Value::F64(x), Ty::I32) => Some(Lit::I32(x as i32)),
            (Value::F64(x), Ty::U32) => Some(Lit::U32(x as u32)),
            (Value::F64(x), Ty::F32) => Some(Lit::F32(x as f32)),
            (
                _,
                Ty::Bool | Ty::Vec(_) | Ty::Ints(_) | Ty::Bools(_) | Ty::Mat(_) | Ty::Struct(_),
            ) => None,
        }
    }

    /// The whole number it is.
    pub(super) fn whole(self) -> Option<i128> {
        match self {
            Value::Lit(Lit::I32(n)) => Some(n.into()),
            Value::Lit(Lit::U32(n)) => Some(n.into()),
            Value::Wide(n) => Some(n),
            Value::F64(x) if x.fract() == 0.0 && x.abs() < 9e15 => Some(x as i128),
            _ => None,
        }
    }
}

impl Builder<'_, '_> {
    /// The value of `e`, when it is made of literals and constants.
    pub(super) fn value(&mut self, e: &hir::Expr) -> Option<Value> {
        match &e.kind {
            H::Lit(hir::Lit::Bool(b)) => Some(Value::Lit(Lit::Bool(*b))),
            H::Lit(hir::Lit::Int(n)) => {
                let wide = *n as i128;
                Some(match self.plain_ty(e.ty) {
                    Some(Ty::I32) => Value::Lit(Lit::I32(wide as i32)),
                    Some(Ty::U32) => Value::Lit(Lit::U32(wide as u32)),
                    _ => Value::Wide(wide),
                })
            }
            H::Lit(hir::Lit::Float(x)) => match self.plain_ty(e.ty) {
                Some(_) => Some(Value::Lit(Lit::F32(*x as f32))),
                None => Some(Value::F64(*x)),
            },
            H::Unary { op, expr } => {
                let x = self.value(expr)?;
                match (op, x) {
                    (_, Value::Lit(x)) => Some(Value::Lit(fold::unary(un_op(*op), x)?.value)),
                    (hir::UnOp::Neg, Value::Wide(n)) => Some(Value::Wide(-n)),
                    (hir::UnOp::Neg, Value::F64(x)) => Some(Value::F64(-x)),
                    _ => None,
                }
            }
            H::Binary { op, lhs, rhs } => {
                let (a, b) = (self.value(lhs)?, self.value(rhs)?);
                match (a, b) {
                    (Value::Lit(a), Value::Lit(b)) => {
                        let op = plain_op(*op)?;
                        let b = match op {
                            BinOp::Shl | BinOp::Shr => fold::convert(Ty::U32, b)?.value,
                            _ => b,
                        };
                        let folded = fold::binary(op, a, b)?.ok()?;
                        Some(Value::Lit(folded.value))
                    }
                    (Value::F64(a), Value::F64(b)) => Some(Value::F64(match op {
                        hir::BinOp::Add => a + b,
                        hir::BinOp::Sub => a - b,
                        hir::BinOp::Mul => a * b,
                        hir::BinOp::Div => a / b,
                        _ => return None,
                    })),
                    _ => None,
                }
            }
            H::Cast(x) => {
                let x = self.value(x)?;
                if let Some(ty) = self.plain_ty(e.ty) {
                    return x.to(ty).map(Value::Lit);
                }
                let t = self.sub(e.ty);
                match self.cx.ty.kind(t) {
                    TyKind::Float(FloatTy::F64) => Some(Value::F64(match x {
                        Value::Lit(Lit::F32(x)) => x.into(),
                        Value::Lit(Lit::I32(n)) => n.into(),
                        Value::Lit(Lit::U32(n)) => n.into(),
                        Value::Lit(Lit::Bool(_)) => return None,
                        Value::Wide(n) => n as f64,
                        Value::F64(x) => x,
                    })),
                    // The wide types an index passes through.
                    TyKind::Int(IntTy::I64) => x.whole().map(Value::Wide),
                    TyKind::Int(IntTy::USize) => x.whole().filter(|n| *n >= 0).map(Value::Wide),
                    _ => None,
                }
            }
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Global(g)) if !g.mutable => {
                    let init = g.init.clone()?;
                    self.value(&init)
                }
                _ => None,
            },
            H::Field { base, index, .. } => {
                let member = self.member(base, *index)?;
                self.value(&member)
            }
            H::Variant { def, variant, .. } => self.enum_number(*def, *variant),
            _ => None,
        }
    }

    /// Field `index` of `base`, a constant of the module that is an object or a struct written out,
    /// or a field of one. Not of an object the program does more with than read its fields: it may
    /// change, and the module keeps it for that (`crate::kept_consts`).
    fn member(&self, base: &hir::Expr, index: u32) -> Option<hir::Expr> {
        let object = match &base.kind {
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Global(g)) if !g.mutable => {
                    let fixed = !g.stored || self.cx.declared_struct(g.ty);
                    g.init.clone().filter(|_| fixed)?
                }
                _ => return None,
            },
            H::Field { base, index, .. } => self.member(base, *index)?,
            _ => return None,
        };
        match object.kind {
            H::AdtLit {
                fields,
                spread: None,
                ..
            } => fields.into_iter().nth(index as usize),
            _ => None,
        }
    }

    /// The number of a member of an enum of numbers.
    fn enum_number(&self, def: DefId, variant: u32) -> Option<Value> {
        let v = self.cx.enum_info(def)?.variants.get(variant as usize)?;
        let number = v.str_value.is_none() && v.payload.is_empty();
        number.then_some(Value::Wide(v.discriminant.into()))
    }

    /// The constant of the module `e` is a field of, an object written out that the program may
    /// change, and where it is declared.
    pub(super) fn changing_constant(&self, e: &hir::Expr) -> Option<(String, Span)> {
        match &e.kind {
            H::Field { base, .. } => self.changing_constant(base),
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Global(g)) if !g.mutable && g.stored => {
                    let written = matches!(
                        g.init,
                        Some(hir::Expr {
                            kind: H::AdtLit { .. },
                            ..
                        })
                    );
                    written.then(|| (g.name.clone(), g.span))
                }
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn lit(&mut self, l: Lit, span: Span) -> R<Val> {
        if let Lit::F32(x) = l {
            if !x.is_finite() {
                let what = if x.is_nan() {
                    "is `NaN`"
                } else {
                    "is infinite"
                };
                let d = Diagnostic::error(
                    format!("this {what}, which can't be written for the graphics card"),
                    span,
                )
                .with_note("a graphics card may take it that neither occurs");
                return Err(self.tell(d));
            }
        }
        Ok(Val {
            e: Expr::Lit(l),
            ty: l.ty(),
            known: Some(l),
        })
    }

    /// The module's constant `d`, read at `span`.
    pub(super) fn constant(&mut self, d: DefId, span: Span) -> R<ConstId> {
        if let Some(done) = self.consts.get(&d) {
            return *done;
        }
        let made = self.make_constant(d, span);
        // A `let` and the like is wrong wherever it is read, a constant only where it stands.
        if made.is_ok() {
            self.consts.insert(d, made);
        }
        made
    }

    fn make_constant(&mut self, d: DefId, span: Span) -> R<ConstId> {
        let Some(DefInfo::Global(g)) = self.cx.info.get(d.0 as usize) else {
            return Err(Reported);
        };
        let (name, ty, mutable) = (g.name.clone(), g.ty, g.mutable);
        let (init, at) = (g.init.clone(), g.span);
        // The program may change its elements, or did more with it than read them (`crate::kept_consts`).
        let changes = g.stored && !self.cx.ty.is_readonly_array(ty);
        if mutable {
            let does = format!("reads `{name}`, a `let` of its module");
            return Err(self.refuse(&does, span));
        }
        let Some(init) = init else {
            return Err(Reported);
        };
        let elem = match self.cx.ty.kind(ty) {
            TyKind::Array(e) => Some(*e),
            _ => None,
        };
        if elem.is_some() && changes {
            let does = format!("reads `{name}`, an array that may change");
            return Err(self.refuse_with(&does, span, |d| {
                d.with_label(at, "the program writes to it, or passes or keeps it as a whole")
                    .with_note("the graphics card has the elements that are written out here: declare it `readonly T[]`, or pass the array as a parameter")
            }));
        }
        let Some(plain) = self.plain_ty(elem.unwrap_or(ty)) else {
            return Err(self.other_constant(&name, elem.unwrap_or(ty), span, at));
        };
        let elems: Vec<hir::Expr> = match (elem, &init.kind) {
            (None, _) => vec![init],
            (Some(_), H::ArrayLit(xs)) => xs.clone(),
            (Some(e), H::ConstArray(c)) => {
                (c.values.iter().map(|v| v.expr(e, init.span.file))).collect()
            }
            (Some(_), _) => return Err(self.not_written_out(&name, span)),
        };
        if elem.is_some() && (elems.is_empty() || elems.len() > MOST_ELEMENTS) {
            let does = match elems.is_empty() {
                true => format!("reads `{name}`, an empty array"),
                false => format!(
                    "reads `{name}`, an array of {} elements where at most {MOST_ELEMENTS} can be written out",
                    elems.len()
                ),
            };
            return Err(self.refuse(&does, span));
        }
        let (mut values, mut made) = (vec![], vec![]);
        for e in &elems {
            if plain.has_fields() {
                match self.written_out(e, 0)? {
                    Some(v) => made.push(self.held(v.e)),
                    None => return Err(self.not_written_out(&name, e.span)),
                }
                continue;
            }
            let Some(v) = self.value(e).and_then(|v| v.to(plain)) else {
                return Err(self.not_written_out(&name, span));
            };
            self.lit(v, e.span)?;
            values.push(v);
        }
        self.program.consts.push(ir::Const {
            name,
            ty: plain,
            values,
            made,
            table: elem.is_some(),
            span: at,
        });
        Ok(ConstId(self.program.consts.len() - 1))
    }

    pub(super) fn not_written_out(&mut self, name: &str, span: Span) -> Reported {
        let does = format!("reads `{name}`, whose value isn't written out");
        self.refuse_with(&does, span, |d| {
            d.with_note("a constant it reads is a number, a `bool`, a struct, a vector or an array of these, of literals and other constants")
        })
    }

    /// The constant `name`, declared at `at`, is of a type the graphics card lacks.
    fn other_constant(&mut self, name: &str, ty: hir::TyId, span: Span, at: Span) -> Reported {
        let is_f64 = matches!(self.cx.ty.kind(ty), TyKind::Float(FloatTy::F64));
        let what = self.type_text(ty).replacen("is ", "", 1);
        let does = format!("reads `{name}`, {what}");
        self.refuse_with(&does, span, |d| match is_f64 {
            true => (d.with_label(at, "declared here"))
                .with_note(format!("write `const {name}: f32 = …`")),
            false => d.with_label(at, "declared here"),
        })
    }

    /// The whole number `n` as a literal to compare with a `ty`: of that type, or of the other one
    /// where it has no such number (`-1 < xs.length`).
    pub(super) fn whole_beside(n: i128, ty: Ty) -> Option<Lit> {
        let signed = || i32::try_from(n).ok().map(Lit::I32);
        let unsigned = || u32::try_from(n).ok().map(Lit::U32);
        match ty {
            Ty::I32 => signed().or_else(unsigned),
            _ => unsigned().or_else(signed),
        }
    }
}

pub(super) fn un_op(op: hir::UnOp) -> UnOp {
    match op {
        hir::UnOp::Neg => UnOp::Neg,
        hir::UnOp::Not => UnOp::Not,
        hir::UnOp::BitNot => UnOp::BitNot,
    }
}

/// The operators that are one here too (all but `**` and `>>>`, which depends on the sign).
pub(super) fn plain_op(op: hir::BinOp) -> Option<BinOp> {
    use hir::BinOp as B;
    Some(match op {
        B::Add => BinOp::Add,
        B::Sub => BinOp::Sub,
        B::Mul => BinOp::Mul,
        B::Div => BinOp::Div,
        B::Rem => BinOp::Rem,
        B::Eq => BinOp::Eq,
        B::NotEq => BinOp::NotEq,
        B::Lt => BinOp::Lt,
        B::LtEq => BinOp::LtEq,
        B::Gt => BinOp::Gt,
        B::GtEq => BinOp::GtEq,
        B::BitAnd => BinOp::BitAnd,
        B::BitOr => BinOp::BitOr,
        B::BitXor => BinOp::BitXor,
        B::Shl => BinOp::Shl,
        B::Shr => BinOp::Shr,
        B::Pow | B::UShr => return None,
    })
}
