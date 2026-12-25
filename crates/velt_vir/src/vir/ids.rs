//! The numbers a function's code names things of its program by, and another program's in their
//! place.

use super::{
    AggId, Callee, Const, DebugTyId, ExternId, FuncId, Function, Intrinsic, Operand, Place, Proj,
    PtrCallee, Rvalue, StaticId, Stmt, Terminator, Ty,
};

/// The numbers another program has for what a function names; `None` where it has none.
pub(crate) trait NewIds {
    fn agg(&mut self, a: AggId) -> Option<AggId>;
    fn func(&mut self, f: FuncId) -> Option<FuncId>;
    fn ext(&mut self, e: ExternId) -> Option<ExternId>;
    fn stat(&mut self, s: StaticId) -> Option<StaticId>;
    fn debug_ty(&mut self, t: DebugTyId) -> Option<DebugTyId>;
    /// The function does `i`, whose runtime function has to be declared.
    fn does(&mut self, i: Intrinsic) -> Option<()>;
}

impl Function {
    /// Gives the function the numbers `ids` has. `None`: one is missing, and the function is of no
    /// program.
    pub(crate) fn renumber(&mut self, ids: &mut impl NewIds) -> Option<()> {
        let ids = &mut Renumber(ids);
        ids.tys(&mut self.params)?;
        ids.ty(&mut self.ret)?;
        for l in &mut self.locals {
            ids.ty(&mut l.ty)?;
            if let Some(d) = &mut l.debug {
                d.ty = ids.0.debug_ty(d.ty)?;
            }
        }
        for f in &mut self.inline_calls {
            *f = ids.0.func(*f)?;
        }
        for b in &mut self.blocks {
            for s in &mut b.stmts {
                ids.stmt(s)?;
            }
            ids.term(&mut b.term)?;
        }
        Some(())
    }
}

struct Renumber<'a, I>(&'a mut I);

impl<I: NewIds> Renumber<'_, I> {
    fn ty(&mut self, t: &mut Ty) -> Option<()> {
        if let Ty::Agg(a) = t {
            *a = self.0.agg(*a)?;
        }
        Some(())
    }

    fn tys(&mut self, ts: &mut [Ty]) -> Option<()> {
        ts.iter_mut().try_for_each(|t| self.ty(t))
    }

    fn place(&mut self, p: &mut Place) -> Option<()> {
        for pr in &mut p.proj {
            match pr {
                Proj::Field(_) => {}
                Proj::Deref(t) => self.ty(t)?,
                Proj::Cast(a) => *a = self.0.agg(*a)?,
            }
        }
        Some(())
    }

    fn op(&mut self, o: &mut Operand) -> Option<()> {
        match o {
            Operand::Copy(p) => self.place(p),
            Operand::Const(c, t) => {
                match c {
                    Const::Static(s) => *s = self.0.stat(*s)?,
                    Const::Func(f) => *f = self.0.func(*f)?,
                    Const::Extern(e) => *e = self.0.ext(*e)?,
                    Const::Int(_) | Const::Float(_) | Const::Bool(_) | Const::Unit => {}
                }
                self.ty(t)
            }
        }
    }

    fn ops(&mut self, all: &mut [Operand]) -> Option<()> {
        all.iter_mut().try_for_each(|o| self.op(o))
    }

    fn rvalue(&mut self, r: &mut Rvalue) -> Option<()> {
        match r {
            Rvalue::Use(o) | Rvalue::Unary(_, o) => self.op(o),
            Rvalue::Binary(_, a, b) => {
                self.op(a)?;
                self.op(b)
            }
            Rvalue::Cast(o, t) => {
                self.op(o)?;
                self.ty(t)
            }
            Rvalue::AddrOf(p) => self.place(p),
            Rvalue::Aggregate(a, all) => {
                *a = self.0.agg(*a)?;
                self.ops(all)
            }
            Rvalue::Intrinsic(i, all) => {
                self.0.does(*i)?;
                self.ops(all)
            }
        }
    }

    fn stmt(&mut self, s: &mut Stmt) -> Option<()> {
        match s {
            Stmt::Assign(p, r) => {
                self.place(p)?;
                self.rvalue(r)
            }
            Stmt::MemCopy { dst, src, .. } => {
                self.op(dst)?;
                self.op(src)
            }
            Stmt::MemCopyDyn { dst, src, len, .. } => {
                self.op(dst)?;
                self.op(src)?;
                self.op(len)
            }
            Stmt::MemSet { dst, byte, len } => {
                self.op(dst)?;
                self.op(byte)?;
                self.op(len)
            }
            Stmt::Nop => Some(()),
        }
    }

    fn term(&mut self, t: &mut Terminator) -> Option<()> {
        match t {
            Terminator::Goto(_) | Terminator::Unreachable => Some(()),
            Terminator::Branch { cond, .. } => self.op(cond),
            Terminator::Switch { value, .. } => self.op(value),
            Terminator::Return(v) => self.op(v),
            Terminator::Call {
                callee, args, dest, ..
            } => {
                match callee {
                    Callee::Func(f) => *f = self.0.func(*f)?,
                    Callee::Extern(e) => *e = self.0.ext(*e)?,
                    Callee::Ptr(call) => {
                        let PtrCallee {
                            target,
                            params,
                            ret,
                        } = &mut **call;
                        self.op(target)?;
                        self.tys(params)?;
                        self.ty(ret)?;
                    }
                }
                self.ops(args)?;
                dest.iter_mut().try_for_each(|p| self.place(p))
            }
        }
    }
}
