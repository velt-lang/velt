//! Where a read of a late `const` checks that it has its value (`late_consts`), when the read is not one
//! of a value and so left its check to its statement: at the start of the statement, as what the
//! statement reads first; but of one that may not run (`b ? o.name : w.name`, `b && w.ok`, `a ?? w.name`,
//! `xs?.includes(w.name)`), at the start of the part that runs with it. JavaScript throws for a read
//! that runs, and only for that.

use rustc_hash::FxHashMap;
use velt_common::Span;

use super::FnCx;
use crate::hir::{self, Block, Callee, Expr, ExprKind as E, LocalId, Stmt, StmtKind as S, UnOp};

/// What a piece of code does first with a late `const`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    /// Nothing, or only in a part that may not run, which checks by itself.
    Nothing,
    /// It reads it.
    Reads,
    /// It checks its flag.
    Checks,
}

/// A late `const` as this frame knows it: its variable and its flag, and the check of it.
struct Late {
    local: LocalId,
    flag: LocalId,
    check: Stmt,
    /// Was a part that may not run given the check?
    placed: bool,
}

impl FnCx<'_, '_> {
    /// Puts `checks`, those the reads of `stmts` (and of `value`, after them) left, where they belong
    /// (module docs). `consts`: this frame's late `const`s, with their flags.
    pub(crate) fn place_late_checks(
        &self,
        checks: Vec<(LocalId, Expr)>,
        consts: &FxHashMap<LocalId, Option<LocalId>>,
        code: (&mut [Stmt], Option<&mut Expr>),
        span: Span,
    ) -> Vec<Stmt> {
        let (stmts, mut value) = code;
        let mut first = vec![];
        for (flag, stop) in checks {
            let check = self.late_check_stmts(vec![(flag, stop)], span);
            let of = consts.iter().find(|(_, f)| **f == Some(flag));
            let (Some((&local, _)), [stmt]) = (of, &check[..]) else {
                first.extend(check);
                continue;
            };
            let mut late = Late {
                local,
                flag,
                check: stmt.clone(),
                placed: false,
            };
            let mut found = late.stmts(stmts);
            if let (First::Nothing, Some(e)) = (found, value.as_deref_mut()) {
                found = late.expr(e);
            }
            // (A read that left no variable in the code is checked as one that runs.)
            if found == First::Reads || found == First::Nothing && !late.placed {
                first.extend(check);
            }
        }
        first
    }
}

impl Late {
    fn stmts(&mut self, of: &mut [Stmt]) -> First {
        self.in_turn(of.iter_mut(), Self::stmt)
    }

    fn exprs<'e>(&mut self, of: impl IntoIterator<Item = &'e mut Expr>) -> First {
        self.in_turn(of, Self::expr)
    }

    /// What `of`, which run one after the other, do first.
    fn in_turn<T>(
        &mut self,
        of: impl IntoIterator<Item = T>,
        each: impl Fn(&mut Self, T) -> First,
    ) -> First {
        (of.into_iter())
            .map(|x| each(self, x))
            .find(|f| *f != First::Nothing)
            .unwrap_or(First::Nothing)
    }

    fn block(&mut self, b: &mut Block) -> First {
        match self.stmts(&mut b.stmts) {
            First::Nothing => b.value.as_mut().map_or(First::Nothing, |e| self.expr(e)),
            found => found,
        }
    }

    /// `b` may not run: a read in it checks at its start.
    fn block_apart(&mut self, b: &mut Block) {
        if self.block(b) == First::Reads {
            b.stmts.insert(0, self.check.clone());
            self.placed = true;
        }
    }

    /// As [`Self::block_apart`], of an expression.
    fn apart(&mut self, e: &mut Expr) {
        if self.expr(e) != First::Reads {
            return;
        }
        self.placed = true;
        let check = self.check.clone();
        if let E::Block(b) = &mut e.kind {
            return b.stmts.insert(0, check);
        }
        let (ty, span) = (e.ty, e.span);
        let unset = E::Lit(hir::Lit::Null);
        let value = Expr {
            kind: std::mem::replace(&mut e.kind, unset),
            ty,
            span,
        };
        e.kind = E::Block(Block {
            stmts: vec![check],
            value: Some(Box::new(value)),
            span,
        });
    }

    fn is_check(&self, cond: &Expr) -> bool {
        let E::Unary {
            op: UnOp::Not,
            expr,
        } = &cond.kind
        else {
            return false;
        };
        matches!(expr.kind, E::Local(l, _) if l == self.flag)
    }

    fn stmt(&mut self, s: &mut Stmt) -> First {
        match &mut s.kind {
            S::Let { init, .. } => init.as_mut().map_or(First::Nothing, |e| self.expr(e)),
            S::LetPat { init, .. } => self.expr(init),
            S::Expr(e) => self.expr(e),
            S::Return(e) => e.as_mut().map_or(First::Nothing, |e| self.expr(e)),
            S::If { cond, then, els } => {
                if self.is_check(cond) {
                    return First::Checks;
                }
                let found = self.expr(cond);
                if found == First::Nothing {
                    self.block_apart(then);
                    els.iter_mut().for_each(|b| self.block_apart(b));
                }
                found
            }
            S::While {
                cond, body, step, ..
            } => {
                let found = self.expr(cond);
                if found == First::Nothing {
                    self.block_apart(body);
                    step.iter_mut().for_each(|e| self.apart(e));
                }
                found
            }
            S::ForOf { iter, body, .. } => {
                let found = self.expr(iter);
                if found == First::Nothing {
                    self.block_apart(body);
                }
                found
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                // (What `body` throws is the `catch`'s, so its check stays in it.)
                self.block_apart(body);
                catch.iter_mut().for_each(|(_, b)| self.block_apart(b));
                finally.iter_mut().for_each(|b| self.block_apart(b));
                First::Nothing
            }
            S::Break(_) | S::Continue(_) => First::Nothing,
            S::Block(b) => self.block(b),
        }
    }

    fn expr(&mut self, e: &mut Expr) -> First {
        match &mut e.kind {
            E::Lit(_) | E::ConstArray(_) | E::Global(_) | E::FnRef(..) | E::Closure(_) => {
                First::Nothing
            }
            E::Local(l, _) if *l == self.local => First::Reads,
            E::Local(..) => First::Nothing,
            E::Unary { expr: x, .. }
            | E::Cast(x)
            | E::Await(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Upcast(x)
            | E::Downcast(x)
            | E::ToDyn { expr: x, .. }
            | E::Throw(x)
            | E::Field { base: x, .. } => self.expr(x),
            E::Binary { lhs, rhs, .. } => self.exprs([&mut **lhs, &mut **rhs]),
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.exprs([&mut **place, &mut **value])
            }
            E::Index { base, index, .. } => self.exprs([&mut **base, &mut **index]),
            E::Logical { lhs, rhs, .. } => {
                let found = self.expr(lhs);
                if found == First::Nothing {
                    self.apart(rhs);
                }
                found
            }
            E::If { cond, then, els } => {
                let found = self.expr(cond);
                if found == First::Nothing {
                    self.apart(then);
                    self.apart(els);
                }
                found
            }
            E::Match { scrutinee, arms } => {
                let found = self.expr(scrutinee);
                if found == First::Nothing {
                    for a in arms {
                        a.guard.iter_mut().for_each(|g| self.apart(g));
                        self.apart(&mut a.body);
                    }
                }
                found
            }
            E::Call { callee, args } => {
                let of = match callee {
                    Callee::Indirect(c) => Some(&mut **c),
                    _ => None,
                };
                self.exprs(of.into_iter().chain(args))
            }
            E::Block(b) => self.block(b),
            E::AdtLit { fields, spread, .. } => {
                let from = spread
                    .as_ref()
                    .is_some_and(|s| s.sources.contains(&self.local));
                match from {
                    true => First::Reads,
                    false => self.exprs(fields),
                }
            }
            E::Variant { args: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::New { args: xs, .. } => self.exprs(xs),
        }
    }
}
