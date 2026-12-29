//! Type checking of places, operands, rvalues, statements and terminators (ids in range, operand
//! type agreement, call signatures, noreturn calls followed by `Unreachable`).

use super::FnCheck;
use crate::lower::successors;
use crate::vir::*;

type R<T> = Result<T, String>;

impl FnCheck<'_> {
    pub(super) fn place_ty(&self, pl: &Place) -> R<Ty> {
        let local = self.f.locals.get(pl.local.0 as usize);
        let mut t = local
            .ok_or_else(|| format!("unknown local _{}", pl.local.0))?
            .ty;
        for pr in &pl.proj {
            t = match (pr, t) {
                (Proj::Field(n), Ty::Agg(a)) => {
                    let fields = &self.p.aggs[a.0 as usize].fields;
                    fields
                        .get(*n as usize)
                        .ok_or_else(|| {
                            format!("invalid projection: field {n} out of range for agg#{}", a.0)
                        })?
                        .0
                }
                (Proj::Deref(to), Ty::Ptr) => self.check_ty(*to)?,
                (Proj::Cast(a), Ty::Agg(_)) => self.check_ty(Ty::Agg(*a))?,
                (pr, t) => return Err(format!("invalid projection {pr:?} on {t:?}")),
            };
        }
        Ok(t)
    }

    fn check_ty(&self, t: Ty) -> R<Ty> {
        match t {
            Ty::Agg(a) if a.0 as usize >= self.p.aggs.len() => Err(format!("unknown agg#{}", a.0)),
            t => Ok(t),
        }
    }

    fn operand_ty(&self, o: &Operand) -> R<Ty> {
        match o {
            Operand::Copy(pl) => self.place_ty(pl),
            Operand::Const(c, t) => self.const_ty(c, *t),
        }
    }

    fn const_ty(&self, c: &Const, t: Ty) -> R<Ty> {
        self.check_ty(t)?;
        let in_range = |id: u32, len: usize, what: &str| {
            if (id as usize) < len {
                Ok(t == Ty::Ptr)
            } else {
                Err(format!("unknown {what} #{id}"))
            }
        };
        let ok = match c {
            Const::Int(i) => {
                t.is_int() || t == Ty::Ptr || t == Ty::Bool || (t == Ty::V128 && i.get() == 0)
            }
            Const::Float(_) => t.is_float(),
            Const::Bool(_) => t == Ty::Bool,
            Const::Unit => t == Ty::Unit,
            Const::Static(s) => in_range(s.0, self.p.statics.len(), "static")?,
            Const::Func(x) => in_range(x.0, self.p.funcs.len(), "function")?,
            Const::Extern(x) => {
                let ok = in_range(x.0, self.p.externs.len(), "extern")?;
                let symbol = &self.p.externs[x.0 as usize].symbol;
                if super::inline_extern(symbol) {
                    return Err(format!(
                        "the address of `{symbol}` is taken, but it is an inline operation"
                    ));
                }
                ok
            }
        };
        if ok {
            Ok(t)
        } else {
            Err(format!("constant {c:?} does not fit type {t:?}"))
        }
    }

    fn scalar_operand(&self, o: &Operand) -> R<Ty> {
        let t = self.operand_ty(o)?;
        if !t.is_scalar() {
            return Err(format!("expected a scalar operand, found {t:?}"));
        }
        Ok(t)
    }

    fn rvalue_ty(&self, rv: &Rvalue) -> R<Ty> {
        match rv {
            Rvalue::Use(o) => self.operand_ty(o),
            Rvalue::Unary(op, o) => {
                let t = self.scalar_operand(o)?;
                let ok = match op {
                    UnOp::Neg => t.is_int() || t.is_float(),
                    UnOp::Not => t == Ty::Bool,
                    UnOp::BitNot => t.is_int(),
                };
                ok.then_some(t)
                    .ok_or_else(|| format!("{op:?} not applicable to {t:?}"))
            }
            Rvalue::Binary(op, a, b) => {
                self.binary_ty(*op, self.scalar_operand(a)?, self.scalar_operand(b)?)
            }
            Rvalue::Cast(o, to) => {
                let from = self.scalar_operand(o)?;
                let num = |t: Ty| t.is_int() || t.is_float();
                // int → Bool is `!= 0` (not produced by lowering, but backends support it).
                let ok = (num(from) && num(*to))
                    || (from == Ty::Bool && to.is_int())
                    || (from.is_int() && *to == Ty::Bool)
                    || (from.is_int() && *to == Ty::Ptr)
                    || (from == Ty::Ptr && to.is_int());
                ok.then_some(*to)
                    .ok_or_else(|| format!("invalid cast {from:?} as {to:?}"))
            }
            Rvalue::AddrOf(pl) => self.place_ty(pl).map(|_| Ty::Ptr),
            Rvalue::Aggregate(a, ops) => self.aggregate_ty(*a, ops),
            Rvalue::Intrinsic(i, ops) => self.intrinsic_ty(*i, ops),
        }
    }

    /// The result type of intrinsic `i` on `ops`, which must have its operand types.
    fn intrinsic_ty(&self, i: Intrinsic, ops: &[Operand]) -> R<Ty> {
        let (params, ret) = i.signature();
        let tys = ops
            .iter()
            .map(|o| self.scalar_operand(o))
            .collect::<R<Vec<_>>>()?;
        if tys != params {
            return Err(format!(
                "intrinsic {} takes {params:?}, got {tys:?}",
                i.name()
            ));
        }
        // Backends call the runtime function where they have no inline code (`pow`, ToInt32's
        // cold path), so it must be declared.
        let Intrinsic::Math(op) = i else {
            return Ok(ret);
        };
        if !self.p.externs.iter().any(|e| e.symbol == op.symbol()) {
            return Err(format!(
                "intrinsic {} without its runtime function {} declared",
                i.name(),
                op.symbol()
            ));
        }
        Ok(ret)
    }

    fn binary_ty(&self, op: BinOp, ta: Ty, tb: Ty) -> R<Ty> {
        use BinOp::*;
        let ok = match op {
            PtrAdd => ta == Ty::Ptr && matches!(tb, Ty::I64 | Ty::U64),
            Shl | Shr | UShr => ta.is_int() && tb.is_int(),
            _ if ta != tb => return Err(format!("{op:?} operand types differ: {ta:?} vs {tb:?}")),
            Add | Sub | Mul | Div | Rem => ta.is_int() || ta.is_float(),
            BitAnd | BitOr | BitXor => ta.is_int() || ta == Ty::Bool,
            Eq | Ne | Lt | Le | Gt | Ge if ta == Ty::V128 => false,
            Eq | Ne | Lt | Le | Gt | Ge => return Ok(Ty::Bool),
        };
        ok.then_some(ta)
            .ok_or_else(|| format!("{op:?} not applicable to {ta:?}, {tb:?}"))
    }

    fn aggregate_ty(&self, a: AggId, ops: &[Operand]) -> R<Ty> {
        self.check_ty(Ty::Agg(a))?;
        let fields = &self.p.aggs[a.0 as usize].fields;
        if fields.len() != ops.len() {
            return Err(format!(
                "aggregate agg#{} expects {} fields, got {}",
                a.0,
                fields.len(),
                ops.len()
            ));
        }
        for (i, (o, (ft, _))) in ops.iter().zip(fields).enumerate() {
            let t = self.operand_ty(o)?;
            if t != *ft {
                return Err(format!(
                    "aggregate agg#{} field {i}: expected {ft:?}, found {t:?}",
                    a.0
                ));
            }
        }
        Ok(Ty::Agg(a))
    }

    fn expect_operand(&self, o: &Operand, want: Ty, what: &str) -> R<()> {
        match self.operand_ty(o)? {
            t if t == want => Ok(()),
            t => Err(format!("{what} has type {t:?}, expected {want:?}")),
        }
    }

    pub(super) fn check_stmt(&self, s: &Stmt) -> R<()> {
        match s {
            Stmt::Assign(pl, rv) => {
                let (pt, rt) = (self.place_ty(pl)?, self.rvalue_ty(rv)?);
                if pt != rt {
                    return Err(format!(
                        "type mismatch: assignment of {rt:?} to place of type {pt:?}"
                    ));
                }
            }
            Stmt::MemCopy { dst, src, .. } => {
                if self.operand_ty(dst)? != Ty::Ptr || self.operand_ty(src)? != Ty::Ptr {
                    return Err("MemCopy operands must be Ptr".into());
                }
            }
            Stmt::MemCopyDyn { dst, src, len, .. } => {
                self.expect_operand(dst, Ty::Ptr, "memcopy destination")?;
                self.expect_operand(src, Ty::Ptr, "memcopy source")?;
                self.expect_operand(len, Ty::U64, "memcopy length")?;
            }
            Stmt::MemSet { dst, byte, len } => {
                self.expect_operand(dst, Ty::Ptr, "memset destination")?;
                self.expect_operand(byte, Ty::U8, "memset byte")?;
                self.expect_operand(len, Ty::U64, "memset length")?;
            }
            Stmt::Nop => {}
        }
        Ok(())
    }

    pub(super) fn check_term(&self, t: &Terminator) -> R<()> {
        for s in successors(t) {
            if s.0 as usize >= self.f.blocks.len() {
                return Err(format!("unknown block bb{}", s.0));
            }
        }
        let expect = |got: Ty, want: Ty, what: &str| {
            if got == want {
                Ok(())
            } else {
                Err(format!("{what} has type {got:?}, expected {want:?}"))
            }
        };
        match t {
            Terminator::Goto(_) | Terminator::Unreachable => Ok(()),
            Terminator::Branch { cond, .. } => {
                expect(self.operand_ty(cond)?, Ty::Bool, "branch condition")
            }
            Terminator::Switch { value, .. } => match self.operand_ty(value)? {
                vt if vt.is_int() => Ok(()),
                vt => Err(format!("switch on non-integer {vt:?}")),
            },
            Terminator::Return(o) => expect(self.operand_ty(o)?, self.f.ret, "return value"),
            Terminator::Call {
                callee,
                args,
                dest,
                next,
                unwind,
            } => {
                if unwind.is_some() {
                    let resume = matches!(callee, Callee::Extern(e)
                        if self.p.externs.get(e.0 as usize)
                            .is_some_and(|e| crate::eh::is_resume(&e.symbol)));
                    if resume {
                        return Err("a call of velt_eh_resume has an unwind edge".into());
                    }
                }
                self.check_call(callee, args, dest.as_ref(), *next)
            }
        }
    }

    /// (params, ret, noreturn) of a callee.
    /// The parameters, result, `noreturn` and `variadic` of `callee`.
    fn callee_sig<'c>(&'c self, callee: &'c Callee) -> R<(&'c [Ty], Ty, bool, bool)> {
        match callee {
            Callee::Func(fi) => {
                let f = self
                    .p
                    .funcs
                    .get(fi.0 as usize)
                    .ok_or_else(|| format!("unknown function fn#{}", fi.0))?;
                Ok((&f.params, f.ret, false, false))
            }
            Callee::Extern(e) => {
                let e = self
                    .p
                    .externs
                    .get(e.0 as usize)
                    .ok_or_else(|| format!("unknown extern extern#{}", e.0))?;
                Ok((&e.params, e.ret, e.noreturn, e.variadic))
            }
            Callee::Ptr(through) => {
                let (target, params, ret) = (&through.target, &through.params, &through.ret);
                if self.operand_ty(target)? != Ty::Ptr {
                    return Err("indirect call target must be Ptr".into());
                }
                if params.iter().any(|t| !t.is_scalar())
                    || matches!(ret, Ty::Agg(_)) && !self.p.result_words(*ret)
                {
                    return Err("indirect call signature is not scalar-only".into());
                }
                Ok((params, *ret, false, false))
            }
        }
    }

    /// A call through a pointer that is the address of a function known here: by the form the
    /// function has. (What lowering puts in values and tables it checks itself, `stored_forms.rs`.)
    fn check_known_target(&self, callee: &Callee) -> R<()> {
        let Callee::Ptr(through) = callee else {
            return Ok(());
        };
        let Operand::Const(Const::Func(f), _) = &through.target else {
            return Ok(());
        };
        let known = (self.p.funcs.get(f.0 as usize))
            .ok_or_else(|| format!("unknown function fn#{}", f.0))?;
        if known.params != through.params || known.ret != through.ret {
            return Err(format!(
                "`{}` takes {:?} and returns {:?}, and is called as {:?} to {:?}",
                known.symbol, known.params, known.ret, through.params, through.ret
            ));
        }
        Ok(())
    }

    fn check_call(
        &self,
        callee: &Callee,
        args: &[Operand],
        dest: Option<&Place>,
        next: BlockId,
    ) -> R<()> {
        // A math operation is a statement (`Rvalue::Intrinsic`, vir.rs invariant 12), never a
        // direct call of its runtime function: passes and backends know it in that form only.
        if let Callee::Extern(e) = callee {
            let symbol = self.p.externs.get(e.0 as usize).map(|e| e.symbol.as_str());
            if let Some(op) = symbol.and_then(crate::math::MathOp::of_symbol) {
                return Err(format!(
                    "a call of `{}`: math operations are statements (`math.{}(…)`), not calls",
                    op.symbol(),
                    op.name()
                ));
            }
            // velt/arch's instructions run only in a function gated on their feature (sema
            // checks every call of the methods around them; nothing may move one out).
            if let Some(op) = symbol.and_then(crate::arch::ArchOp::of_symbol) {
                if !self.f.target.covers(op.ext()) {
                    return Err(format!(
                        "a call of `{}` in a function not gated on `{}`",
                        op.symbol(),
                        op.ext().name()
                    ));
                }
            }
        }
        let (params, ret, noreturn, variadic) = self.callee_sig(callee)?;
        if params.len() != args.len() && !(variadic && args.len() > params.len()) {
            let name = match callee {
                Callee::Func(f) => &self.p.funcs[f.0 as usize].symbol,
                Callee::Extern(e) => &self.p.externs[e.0 as usize].symbol,
                _ => "a pointer",
            };
            return Err(format!(
                "call passes {} args, callee takes {} (`{name}`)",
                args.len(),
                params.len()
            ));
        }
        // C's default argument promotions are done: nothing narrower than an `int`, no `float`.
        for (i, a) in args.iter().enumerate().skip(params.len()) {
            let at = self.operand_ty(a)?;
            if !matches!(
                at,
                Ty::I32 | Ty::U32 | Ty::I64 | Ty::U64 | Ty::F64 | Ty::Ptr
            ) {
                return Err(format!(
                    "variadic call arg {i}: {at:?} is not a promoted C type"
                ));
            }
        }
        self.check_known_target(callee)?;
        for (i, (a, pt)) in args.iter().zip(params).enumerate() {
            let at = self.operand_ty(a)?;
            if at != *pt {
                return Err(format!("call arg {i}: expected {pt:?}, found {at:?}"));
            }
        }
        match (dest, ret) {
            (None, Ty::Unit) => {}
            // `(Some(dest), Unit)`: a Unit-typed dummy destination is permitted (vir.rs `Ty::Unit`).
            (None, _) => {
                return Err("call result discarded (dest is None for non-Unit callee)".into())
            }
            (Some(d), r) => {
                let dt = self.place_ty(d)?;
                if dt != r {
                    return Err(format!(
                        "call destination has type {dt:?}, callee returns {r:?}"
                    ));
                }
            }
        }
        let nb = &self.f.blocks[next.0 as usize];
        if noreturn && (!nb.stmts.is_empty() || nb.term != Terminator::Unreachable) {
            return Err(format!(
                "noreturn call must continue to an `Unreachable` block (bb{})",
                next.0
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `main` calling `f(x)` through its address, by the form `params` to `ret`.
    fn calling(params: Vec<Ty>, ret: Ty) -> Program {
        let f = Function {
            locals: vec![LocalDecl::new(Ty::F64, None)],
            blocks: vec![BasicBlock {
                stmts: vec![],
                term: Terminator::Return(Operand::Copy(Place::local(Local(0)))),
            }],
            ..Function::new("f".into(), vec![Ty::F64], Ty::F64, Linkage::Internal)
        };
        let args = params.iter().enumerate();
        let args = args
            .map(|(i, _)| Operand::Copy(Place::local(Local(i as u32))))
            .collect();
        let (mut locals, n) = (vec![], params.len() as u32);
        locals.extend(params.iter().map(|&t| LocalDecl::new(t, None)));
        let dest = (ret != Ty::Unit).then(|| Place::local(Local(n)));
        locals.extend(dest.iter().map(|_| LocalDecl::new(ret, None)));
        let target = Operand::Const(Const::Func(FuncId(0)), Ty::Ptr);
        let main = Function {
            locals,
            blocks: vec![
                BasicBlock {
                    stmts: vec![],
                    term: Terminator::Call {
                        callee: Callee::ptr(target, params.clone(), ret),
                        args,
                        dest,
                        next: BlockId(1),
                        unwind: None,
                    },
                },
                BasicBlock {
                    stmts: vec![],
                    term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
                },
            ],
            ..Function::new("main".into(), params, Ty::Unit, Linkage::Internal)
        };
        Program {
            funcs: vec![f, main],
            ..Program::default()
        }
    }

    #[test]
    fn a_call_of_a_known_address_has_the_function_s_form() {
        let verified = |params, ret| {
            let p = calling(params, ret);
            crate::verify_function(&p, FuncId(1), &p.funcs[1])
        };
        assert_eq!(verified(vec![Ty::F64], Ty::F64), Ok(()));
        for (params, ret) in [(vec![Ty::F64, Ty::Ptr], Ty::Unit), (vec![Ty::F64], Ty::I64)] {
            let said = verified(params, ret).expect_err("another form");
            assert!(said[0].contains("`f` takes"), "{said:?}");
        }
    }
}
