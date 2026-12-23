//! Calls: of functions of the program, std and packages, which are checked with what they are
//! called with; and of the operations the compiler knows.

use velt_common::{Diagnostic, Span};

use super::constant::Value;
use super::{Builder, Reported, Val, R};
use crate::gpu::fold;
use crate::gpu::ir::{BinOp, Builtin, Expr, FuncId, Lit, StmtKind, Ty};
use crate::hir::{self, Callee, Def, DefId, Intrinsic, TyId};

/// A call that is checked and not yet made.
enum Made {
    /// A value: an operation, or a call of a function that writes nothing.
    Value(Val),
    /// A call of a function that writes to a buffer or gives nothing.
    Effect(FuncId, Vec<Expr>),
}

impl Builder<'_, '_> {
    /// A call whose value is used.
    pub(super) fn call(&mut self, callee: &Callee, args: &[hir::Expr], e: &hir::Expr) -> R<Val> {
        match self.make_call(callee, args, e)? {
            Made::Value(v) => Ok(v),
            Made::Effect(f, args) => {
                let Some(ty) = self.program.funcs[f.0].ret else {
                    return Err(Reported);
                };
                let t = self.var("", ty, false, None);
                self.emit(StmtKind::Let(t, Some(Expr::Call(f, args))));
                Ok(Val {
                    e: Expr::Var(t),
                    ty,
                    known: None,
                })
            }
        }
    }

    /// A call as a statement.
    pub(super) fn call_stmt(
        &mut self,
        callee: &Callee,
        args: &[hir::Expr],
        e: &hir::Expr,
    ) -> R<()> {
        if let Made::Effect(f, args) = self.make_call(callee, args, e)? {
            self.emit(StmtKind::Call(f, args));
        }
        Ok(())
    }

    fn make_call(&mut self, callee: &Callee, args: &[hir::Expr], e: &hir::Expr) -> R<Made> {
        match callee {
            Callee::Def(d, type_args) => self.call_def(*d, type_args, args, e),
            Callee::Intrinsic(i) => self.intrinsic(*i, args, e).map(Made::Value),
            _ if self.uses_bad(e) => Err(Reported),
            Callee::Indirect(_) => Err(self.refuse_with("calls a function value", e.span, |d| {
                d.with_note(
                    "which function it is must be known while compiling: call it by its name",
                )
            })),
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => Err(self
                .refuse(
                    "calls a method that is chosen while the program runs",
                    e.span,
                )),
        }
    }

    fn call_def(
        &mut self,
        d: DefId,
        type_args: &[TyId],
        args: &[hir::Expr],
        e: &hir::Expr,
    ) -> R<Made> {
        let (params, name) = match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => (
                f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
                hir::declared_fn_name(&f.name).to_string(),
            ),
            _ => return self.native(d, args, e).map(Made::Value),
        };
        if let Some(k) = self.frames.iter().position(|f| f.def == d) {
            return Err(self.recursion(k, e.span));
        }
        let type_args: Vec<TyId> = type_args.iter().map(|t| self.sub(*t)).collect();
        // The arrays are part of which copy of the function is called; the rest is passed.
        let (mut arrays, mut rest) = (vec![], vec![]);
        for (a, ty) in args.iter().zip(&params) {
            match self.is_array(*ty) {
                true => arrays.push(self.array(a)?),
                false => rest.push(a),
            }
        }
        let vals = self.values(rest.into_iter())?;
        let std_error = self.in_std.take();
        let made = self.instance((d, type_args, arrays), e.span);
        let std_error = std::mem::replace(&mut self.in_std, std_error);
        let func = match made {
            Ok(f) => f,
            Err(r) => {
                if self.frames.last().is_some_and(|f| f.is_std) {
                    self.in_std = self.in_std.take().or(std_error);
                } else if self.called_std(d) {
                    let does = format!("calls `{name}`");
                    self.refuse_with(&does, e.span, |d| match std_error {
                        Some(why) => d.with_note(why),
                        None => d,
                    });
                }
                return Err(r);
            }
        };
        let args: Vec<Expr> = vals.into_iter().map(|v| v.e).collect();
        let f = &self.program.funcs[func.0];
        Ok(match (f.writes, f.ret) {
            (false, Some(ty)) => Made::Value(Val {
                e: Expr::Call(func, args),
                ty,
                known: None,
            }),
            (writes, _) => {
                self.f.writes |= writes;
                Made::Effect(func, args)
            }
        })
    }

    /// A call of `d`, which has no body: `x.toBits()` and `f32.fromBits(n)` are, in std, calls of
    /// operations the compiler has.
    fn native(&mut self, d: DefId, args: &[hir::Expr], e: &hir::Expr) -> R<Val> {
        let to = match self.cx.try_fn(d).map(|f| f.name.as_str()) {
            Some("velt_math_f32_bits") => Ty::U32,
            Some("velt_math_bits_f32") => Ty::F32,
            _ => return Err(self.refuse("calls native code", e.span)),
        };
        let [x] = args else {
            return Err(Reported);
        };
        let x = self.expr(x)?;
        let value = match x.known {
            Some(Lit::F32(x)) => Some(Lit::U32(x.to_bits())),
            Some(Lit::U32(n)) => Some(Lit::F32(f32::from_bits(n))),
            _ => None,
        };
        let made = Expr::Bits(to, Box::new(x.e));
        match value {
            Some(value) => self.folded(made, fold::Folded { value, same: true }, e.span),
            None => Ok(Val {
                e: made,
                ty: to,
                known: None,
            }),
        }
    }

    fn called_std(&self, d: DefId) -> bool {
        match self.cx.info.get(d.0 as usize) {
            Some(crate::defs::DefInfo::Fn(f)) => {
                self.cx.modules.get(f.module).is_some_and(|m| m.is_std)
            }
            _ => false,
        }
    }

    /// The function being checked calls frame `k` again, at `span`.
    fn recursion(&mut self, k: usize, span: Span) -> Reported {
        let names: Vec<&str> = self.frames[k..].iter().map(|f| f.name.as_str()).collect();
        let round = format!("{} → {}", names.join(" → "), names[0]);
        let msg = match names.len() {
            1 => format!("`{}` calls itself", names[0]),
            _ => format!("`{}` calls itself through others", names[0]),
        };
        let msg = format!("{msg} ({round}): this can't run on the graphics card");
        // Where the round begins, which is the same whoever finds it.
        let at = self.frames.get(k + 1).map_or(span, |f| f.call);
        let rest = self.frames.split_off(k + 1);
        let d = Diagnostic::error(msg, at).with_note("there is no stack there: write it as a loop");
        let told = self.tell(d);
        self.frames.extend(rest);
        told
    }

    /// An operation the compiler knows.
    fn intrinsic(&mut self, i: Intrinsic, args: &[hir::Expr], e: &hir::Expr) -> R<Val> {
        use Intrinsic as I;
        let does = match i {
            I::Sqrt | I::Floor | I::Ceil | I::Trunc | I::FAbs | I::Round
                if self.plain_ty(e.ty) == Some(Ty::F32) =>
            {
                let [x] = args else {
                    return Err(Reported);
                };
                let x = self.expr(x)?;
                return self.rounding(i, x, e.span);
            }
            I::Truthy => {
                let [x] = args else {
                    return Err(Reported);
                };
                return self.truthy(x, e.span);
            }
            I::Share | I::Clone => match args {
                [x] => return self.expr(x),
                _ => return Err(Reported),
            },
            I::ArrayPush | I::ArrayPop | I::ArrayRemove | I::ArrayTruncate => {
                return Err(self.refuse_with("changes an array's length", e.span, |d| {
                    d.with_note("an array has the length there that it came with")
                }))
            }
            I::Print | I::PrintErr => "prints",
            I::Panic | I::Exit => "stops the program",
            _ => return Err(self.refuse_value(e)),
        };
        Err(self.refuse(does, e.span))
    }

    fn truthy(&mut self, x: &hir::Expr, span: Span) -> R<Val> {
        let x = self.expr(x)?;
        let zero = match x.ty {
            Ty::Bool => return Ok(x),
            ty => Value::Wide(0).to(ty).ok_or(Reported)?,
        };
        let zero = self.lit(zero, span)?;
        self.plain_binary(BinOp::NotEq, x, zero, span)
    }

    fn rounding(&mut self, i: Intrinsic, mut x: Val, span: Span) -> R<Val> {
        let builtin = match i {
            Intrinsic::Sqrt => Builtin::Sqrt,
            Intrinsic::Floor => Builtin::Floor,
            Intrinsic::Ceil => Builtin::Ceil,
            Intrinsic::Trunc => Builtin::Trunc,
            Intrinsic::FAbs => Builtin::Abs,
            _ => {
                // JavaScript's `round`: a half goes up. `floor(x + 0.5)` would round `x + 0.5`.
                if !self.stays(&x.e) {
                    let at = self.f.out.len();
                    self.keep(&mut x, at);
                }
                let down = |x: &Val| Expr::Builtin(Builtin::Floor, vec![x.e.clone()]);
                let float = |x| Expr::Lit(Lit::F32(x));
                let two = |op, a, b| Expr::Binary(op, Box::new(a), Box::new(b));
                let up = two(BinOp::Add, down(&x), float(1.0));
                let over = two(BinOp::Sub, x.e.clone(), down(&x));
                let cond = two(BinOp::GtEq, over, float(0.5));
                return Ok(Val {
                    e: Expr::Select(Box::new([cond, up, down(&x)])),
                    ty: Ty::F32,
                    known: None,
                });
            }
        };
        if let Some(Lit::F32(k)) = x.known {
            let made = Expr::Builtin(builtin, vec![x.e]);
            return self.folded(made, fold::builtin(builtin, k), span);
        }
        Ok(Val {
            e: Expr::Builtin(builtin, vec![x.e]),
            ty: Ty::F32,
            known: None,
        })
    }
}
