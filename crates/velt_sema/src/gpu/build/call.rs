//! Calls: of functions of the program, std and packages, which are checked with what they are
//! called with; and of the operations the compiler knows.

use velt_common::{std_hook, Diagnostic, Span};

use super::constant::Value;
use super::{Builder, Reported, Val, R};
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::gpu::fold;
use crate::gpu::ir::{Array, BinOp, Builtin, Expr, FuncId, Lit, StmtKind, Ty};
use crate::hir::{self, Callee, Def, DefId, ExprKind as H, Intrinsic, TyId, TyKind};

/// A call that is checked and not yet made.
enum Made {
    /// A value: an operation, or a call of a function that writes nothing.
    Value(Val),
    /// A call of a function that writes to a buffer or gives nothing.
    Effect(FuncId, Vec<Expr>),
    /// What it does is a statement, which is made.
    Done,
}

impl Builder<'_, '_> {
    /// A call whose value is used.
    pub(super) fn call(&mut self, callee: &Callee, args: &[hir::Expr], e: &hir::Expr) -> R<Val> {
        match self.make_call(callee, args, e)? {
            Made::Value(v) => Ok(v),
            Made::Done => Err(Reported),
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
            Callee::Indirect(f) => match self.constant_function(f) {
                Some((d, _)) if args.iter().any(|a| self.may_be_left_out(a)) => {
                    let full = self.cx.fn_info(d).name.clone();
                    let name = self.fn_name(d, &full);
                    let does = format!(
                        "calls `{name}`, a `const` that holds a function with a default or optional parameter"
                    );
                    Err(self.refuse_with(&does, e.span, |d| {
                        d.with_note("that can't be a helper yet: write it as a `function`")
                    }))
                }
                Some((d, type_args)) => self.call_def(d, &type_args, args, e),
                None => Err(self.refuse_with("calls a function value", e.span, |d| {
                    d.with_note(
                        "which function it is must be known while compiling: write it as a `function`, or a `const` of the module that holds one, and call that",
                    )
                })),
            },
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => Err(self
                .refuse(
                    "calls a method that is chosen while the program runs",
                    e.span,
                )),
        }
    }

    /// Is `a` passed to a parameter with a default value, or an optional one? A call of a function
    /// value passes `undefined` for one it leaves out, a call by name the default itself.
    fn may_be_left_out(&self, a: &hir::Expr) -> bool {
        matches!(self.cx.ty.kind(a.ty), TyKind::Option(..))
    }

    /// The function that `f`, a constant of a module, holds: `const mix = (a: f32, b: f32) => …`.
    fn constant_function(&mut self, f: &hir::Expr) -> Option<(DefId, Vec<TyId>)> {
        let mut e = f.clone();
        // A constant may be another one: `const lerp = mix`.
        for _ in 0..16 {
            let H::Global(g) = e.kind else {
                return None;
            };
            let Some(DefInfo::Global(def)) = self.cx.info.get(g.0 as usize) else {
                return None;
            };
            let init = def.init.as_ref().filter(|_| !def.mutable)?;
            match &init.kind {
                H::Closure(d) => {
                    let d = *d;
                    let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
                        return None;
                    };
                    if !f.captures.is_empty() {
                        return None;
                    }
                    let name = hir::declared_fn_name(&def.name).to_string();
                    self.arrows.entry(d).or_insert(name);
                    return Some((d, vec![]));
                }
                H::FnRef(d, type_args) => return Some((*d, type_args.clone())),
                H::Global(_) => e = init.clone(),
                H::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } if args.len() == 1 => e = args[0].clone(),
                _ => return None,
            }
        }
        None
    }

    /// What messages and the text call `d`, whose qualified name is `full`: an arrow function has
    /// the name of the constant that holds it.
    pub(super) fn fn_name(&self, d: DefId, full: &str) -> String {
        let full = crate::overloads::sig_of(full).unwrap_or(full);
        match self.arrows.get(&d) {
            Some(name) => name.clone(),
            // `Vec2.[Symbol.add]`.
            None => match full.rfind(".[") {
                Some(at) if full.ends_with(']') => full[at + 1..].to_string(),
                _ => hir::declared_fn_name(full).to_string(),
            },
        }
    }

    fn call_def(
        &mut self,
        d: DefId,
        type_args: &[TyId],
        args: &[hir::Expr],
        e: &hir::Expr,
    ) -> R<Made> {
        if let Some(done) = self.store_texel(d, args, e.span) {
            return done.map(|()| Made::Done);
        }
        if let Some(v) = self.texture_call(d, args) {
            return v.map(Made::Value);
        }
        if let Some(v) = self.atomic_add(d, args, e.span) {
            return v.map(Made::Value);
        }
        if let Some(v) = self.vector_call(d, args, e.span) {
            return v.map(Made::Value);
        }
        // By name first: a hook sema calls by itself (`Math` of `f32`s, a `number` stored as an
        // integer) is unchecked, without a body here, where only a function that isn't live calls
        // it: a package's that the program doesn't use (docs/internals/design/lazy-std.md).
        if let ([x], Some(ty)) = (args, self.number_store(d)) {
            let x = self.low_bits(x)?;
            return self.convert(ty, x, e.span).map(Made::Value);
        }
        if let Some(v) =
            (self.card_word(d, args, e.span)).or_else(|| self.math_hook(d, args, e.span))
        {
            return v.map(Made::Value);
        }
        let (params, name) = match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => (
                f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
                self.fn_name(d, &f.name),
            ),
            _ => return self.native(d, args, e).map(Made::Value),
        };
        if let Some(k) = self.frames.iter().position(|f| f.def == d) {
            return Err(self.recursion(k, e.span));
        }
        let type_args: Vec<TyId> = type_args.iter().map(|t| self.sub(*t)).collect();
        if let Some(k) = (params.iter()).position(|t| self.cx.ty.nothing_of(*t).is_some()) {
            return Err(self.left_out(d, k, &name, e));
        }
        // A marked function that is called has `null` to give, too ([`super::discard`]).
        let gives_null = |f: &hir::FnDef| self.cx.ty.nothing_of(f.ret).is_some();
        if self.cx.gpu.marked.contains(&d)
            && matches!(&self.cx.defs[d.0 as usize], Some(Def::Fn(f)) if gives_null(f))
        {
            return Err(self.refuse_value(e));
        }
        // The arrays are part of which copy of the function is called; the rest is passed.
        let (mut arrays, mut rest) = (vec![], vec![]);
        for (a, ty) in args.iter().zip(&params) {
            match self.is_bound(*ty) {
                true => match self.array(a)? {
                    Array::Local(v) => return Err(self.passes_array(v, d, &name, a.span)),
                    array => arrays.push(array),
                },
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
                if self.frames.last().is_some_and(|f| f.told_at_call) {
                    self.in_std = self.in_std.take().or(std_error);
                } else if self.is_signature(d) && !self.called_std(d) {
                    if std_error.is_some() {
                        let does = format!("calls `{name}`, which has overloads");
                        self.refuse_with(&does, e.span, |d| {
                            d.with_note("nothing there tells the types of a value apart: write a function for each")
                        });
                    }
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
        self.touch_call(func, &args, e.span);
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

    /// `d`, called `name` and called by `e`, fills in its parameter `k` itself where it is left out.
    fn left_out(&mut self, d: DefId, k: usize, name: &str, e: &hir::Expr) -> Reported {
        if self.called_std(d) {
            return self.refuse_value(e);
        }
        // With `this`, which a method's `FnInfo::params` leave out.
        let param = match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => &f.body.locals[f.params[k].local.0 as usize].name,
            _ => return Reported,
        };
        let does = format!("calls `{name}`, whose parameter `{param}` may be left out");
        self.refuse_with(&does, e.span, |d| {
            d.with_note("nothing there is `undefined`: give it a type without `?` and `null`, and a default that uses no other parameter, or none")
        })
    }

    /// The type std's `d` stores a `number` as, into an element of an integer array.
    fn number_store(&self, d: DefId) -> Option<Ty> {
        let is = |name: &str| matches!(self.cx.std_def(name), Some(Item::Def(f)) if f == d);
        if is(std_hook!(number_to_u32)) {
            return Some(Ty::U32);
        }
        is(std_hook!(number_to_i32)).then_some(Ty::I32)
    }

    /// A call of `d`, which has no body: `x.toBits()` and `f32.fromBits(n)` are, in std, calls of
    /// operations the compiler has.
    fn native(&mut self, d: DefId, args: &[hir::Expr], e: &hir::Expr) -> R<Val> {
        let to = match self.cx.try_fn(d).map(|f| f.name.as_str()) {
            Some("velt_math_f32_bits") => Ty::U32,
            Some("velt_math_bits_f32") => Ty::F32,
            Some("velt_math_to_int32") => {
                let [x] = args else {
                    return Err(Reported);
                };
                let x = self.low_bits(x)?;
                return self.convert(Ty::I32, x, e.span);
            }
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

    /// Is `d` a signature of a function with overloads? Its body passes the arguments on to the
    /// implementation ([`crate::overloads`]).
    pub(super) fn is_signature(&self, d: DefId) -> bool {
        let info = self.cx.try_fn(d);
        info.is_some_and(|f| crate::overloads::sig_of(&f.name).is_some())
    }

    pub(super) fn called_std(&self, d: DefId) -> bool {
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
            I::Same
                if matches!(
                    args.first().map(|x| self.plain_ty(x.ty)),
                    Some(Some(Ty::Vec(_) | Ty::Ints(_)))
                ) =>
            {
                let vals = self.values(args.iter())?;
                return Ok(Val {
                    e: Expr::Builtin(Builtin::Equal, vals.into_iter().map(|v| v.e).collect()),
                    ty: Ty::Bool,
                    known: None,
                });
            }
            I::Share | I::Clone => match args {
                [x] => return self.expr(x),
                _ => return Err(Reported),
            },
            I::ArrayPush | I::ArrayPop | I::ArrayRemove | I::ArrayTake | I::ArrayTruncate => {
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
}
