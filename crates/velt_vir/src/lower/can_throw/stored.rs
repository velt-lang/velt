//! The rule the answers of function types rest on, checked in a compiler with debug assertions: a
//! function value is only ever stored in, passed to or returned as a place of its own type. A
//! conversion to another function type makes a closure of that type (sema's wrappers), which the
//! solver sees made. Lowered without one, a function that throws would be called through a type
//! nobody saw a throwing function made of, and its error lost.
//!
//! What std keeps in raw memory (`slotPut`, `slotTake`) has no place of a type. So that what puts a
//! function there and what takes it out can mean one type, neither names a type parameter in it:
//! `(p: Ptr<T>) => void` is another type for each `T`, and none of them `(p: Ptr<void>) => void`.
//! (That both are the same is `scripts/std-lint`'s to see, in the text of std.)

use velt_sema::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, Program, StmtKind as S};
use velt_sema::hir::{FnDef, Intrinsic as I, Mentions, TyId, TyKind, TyTable};

use super::super::frame_envs::children;
use super::types::{alike, fill};

/// Checks the body of `f`.
pub(super) fn check(p: &Program, types: &mut TyTable, f: &FnDef) {
    Check { p, types, f }.block(&f.body.block);
}

struct Check<'a> {
    p: &'a Program,
    types: &'a mut TyTable,
    f: &'a FnDef,
}

impl Check<'_> {
    /// `value` goes to a place of type `to`, in the type parameters `targs` stand for.
    fn goes(&mut self, value: &Expr, to: TyId, targs: Option<&[TyId]>) {
        if !matches!(self.types.kind(value.ty), TyKind::FnPtr { .. }) {
            return;
        }
        let to = match targs {
            None => to,
            Some(ts) => {
                let binds = ts.iter().map(|&t| Some(t)).collect();
                fill(self.types, to, &binds)
            }
        };
        let is_fn = matches!(self.types.kind(to), TyKind::FnPtr { .. });
        if is_fn && !alike(self.p, self.types, value.ty, to, &mut vec![]) {
            super::super::ice(format_args!(
                "`{}` uses a function value as one of another type without a function made for it ({:?} as {:?})",
                self.f.name,
                self.types.kind(value.ty),
                self.types.kind(to),
            ));
        }
    }

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(&s.kind);
        }
        if let Some(e) = &b.value {
            self.expr(e);
        }
    }

    fn stmt(&mut self, s: &S) {
        match s {
            S::Let { local, init } => {
                if let Some(e) = init {
                    self.goes(e, self.f.body.locals[local.0 as usize].ty, None);
                    self.expr(e);
                }
            }
            S::LetPat { init, .. } => self.expr(init),
            S::Expr(e) => self.expr(e),
            S::Return(e) => {
                if let Some(e) = e {
                    self.goes(e, self.f.ret, None);
                    self.expr(e);
                }
            }
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|b| self.block(b));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond);
                self.block(body);
                step.iter().for_each(|e| self.expr(e));
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                catch.iter().for_each(|(_, b)| self.block(b));
                finally.iter().for_each(|b| self.block(b));
            }
            S::Break(_) | S::Continue(_) => {}
            S::Block(b) => self.block(b),
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Block(b) => return self.block(b),
            E::Assign { place, value } => self.goes(value, place.ty, None),
            E::If { then, els, .. } => {
                self.goes(then, e.ty, None);
                self.goes(els, e.ty, None);
            }
            E::ArrayLit(xs) => {
                if let TyKind::Array(t) = *self.types.kind(e.ty) {
                    xs.iter().for_each(|x| self.goes(x, t, None));
                }
            }
            E::AdtLit {
                def,
                type_args,
                fields,
                ..
            } => {
                if let Def::Adt(a) = self.p.def(*def) {
                    for (x, f) in fields.iter().zip(&a.fields) {
                        self.goes(x, f.ty, Some(type_args));
                    }
                }
            }
            E::Call { callee, args } => match callee {
                Callee::Def(d, targs) => self.args(*d, targs, args),
                Callee::Indirect(f) => {
                    if let TyKind::FnPtr { params, .. } = self.types.kind(f.ty).clone() {
                        for (x, t) in args.iter().zip(params) {
                            self.goes(x, t, None);
                        }
                    }
                }
                Callee::Intrinsic(I::SlotPut | I::SlotStore | I::SlotTransfer) => {
                    args.last().into_iter().for_each(|x| self.raw(x.ty));
                }
                Callee::Intrinsic(I::SlotTake) => self.raw(e.ty),
                _ => {}
            },
            _ => {}
        }
        children(e, &mut |x| self.expr(x));
    }

    /// A value of type `t` goes into raw memory or comes out of it.
    fn raw(&self, t: TyId) {
        let named = self.types.may_mention(t, Mentions::PARAM);
        if named && matches!(self.types.kind(t), TyKind::FnPtr { .. }) {
            super::super::ice(format_args!(
                "`{}` keeps a function value in raw memory as {:?}, which is another type for each type argument: make a closure of one type around it",
                self.f.name,
                self.types.kind(t),
            ));
        }
    }

    fn args(&mut self, d: DefId, targs: &[TyId], args: &[Expr]) {
        if let Def::Fn(f) = self.p.def(d) {
            for (x, p) in args.iter().zip(&f.params) {
                self.goes(x, p.ty, Some(targs));
            }
        }
    }
}
