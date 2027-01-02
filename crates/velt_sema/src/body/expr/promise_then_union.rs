//! `p.then(f)`, `p.catch(g)` and `p.finally(h)` with a callback that may give a promise or not
//! (`() => Promise<T> | undefined`, `(v) => T | Promise<T>`): as in JS its promise is adopted, and
//! another value is the result as it is. std's functions (`promiseThen`, `promiseThenAsync`) are
//! for a callback that always does one of them, so the call is that of an async arrow, whose
//! `return` tells the two apart (`awaited_union`) and takes the steps of each:
//! `(async () => f(await p))()`. `finally` waits for `Promise.resolve(h())`.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, StmtKind as S};

use super::callback::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

const PROMISE: &str = "<then promise>";
const VALUE: &str = "<then value>";
const REASON: &str = "<then reason>";

impl FnCx<'_, '_> {
    /// Does a callback of type `t` give a promise that may be missing, or among other values?
    pub(super) fn gives_promise_or_value(&mut self, t: TyId, span: Span) -> bool {
        match *self.cx.ty.kind(t) {
            TyKind::FnPtr { ret, .. } => self.awaited_union(ret, span).is_some(),
            _ => false,
        }
    }

    /// `recv.<method>(…)` with the callbacks `fs`, one of which does (module docs); `value` and
    /// `reason` are what the promise gives and rejects with.
    pub(super) fn then_promise_or_value(
        &mut self,
        method: &str,
        recv: hir::Expr,
        fs: Vec<hir::Expr>,
        (value, reason): (TyId, TyId),
        span: Span,
    ) -> hir::Expr {
        let takes: Vec<bool> = (fs.iter())
            .map(|f| matches!(self.cx.ty.kind(f.ty), TyKind::FnPtr { params, .. } if !params.is_empty()))
            .collect();
        let marks = self.env.locals.len();
        self.env.locals.push((REASON.into(), reason));
        let mut temps = vec![recv];
        temps.extend(fs);
        let shape = Shape {
            method,
            takes,
            void: value == self.cx.ty.unit,
            rejects: !self.cx.ty.is_bottom(reason),
            span,
        };
        let h = self.then_with_temps(&shape, temps.into_iter(), vec![]);
        self.env.locals.truncate(marks);
        h
    }

    /// The call once the promise and the callbacks are held in variables.
    fn then_with_temps(
        &mut self,
        shape: &Shape,
        mut rest: std::vec::IntoIter<hir::Expr>,
        held: Vec<ast::Expr>,
    ) -> hir::Expr {
        let Some(h) = rest.next() else {
            return self.expr(&shape.call(&held), None, Want::Move);
        };
        let name = match held.len() {
            0 => PROMISE.to_string(),
            n => format!("<then callback {n}>"),
        };
        let at = h.span;
        self.with_temp(&name, h, at, shape.span, |s, v| {
            let mut held = held;
            held.push(v.clone());
            s.then_with_temps(shape, rest, held)
        })
    }
}

/// A call of `then`, `catch` or `finally`.
struct Shape<'a> {
    method: &'a str,
    /// Per callback: does it take an argument?
    takes: Vec<bool>,
    /// The promise gives nothing.
    void: bool,
    /// The promise may reject.
    rejects: bool,
    span: Span,
}

impl Shape<'_> {
    fn expr(&self, kind: E) -> ast::Expr {
        synth(kind, self.span)
    }

    fn stmt(&self, kind: S) -> ast::Stmt {
        ast::Stmt {
            kind,
            span: self.span,
        }
    }

    fn ident(&self, name: &str) -> ast::Ident {
        ast::Ident {
            name: name.into(),
            span: self.span,
        }
    }

    fn name(&self, name: &str) -> ast::Expr {
        self.expr(E::Ident(self.ident(name)))
    }

    /// Callback `i` called with `arg`, where it takes one and there is one.
    fn callback(&self, held: &[ast::Expr], i: usize, arg: Option<ast::Expr>) -> ast::Expr {
        self.expr(E::Call {
            callee: Box::new(held[i + 1].clone()),
            type_args: vec![],
            args: arg.filter(|_| self.takes[i]).into_iter().collect(),
            optional: false,
        })
    }

    fn arrow(&self, body: ast::ArrowBody, is_async: bool) -> ast::Expr {
        self.expr(E::Arrow {
            type_params: vec![].into(),
            params: vec![].into(),
            ret: None,
            throws: None,
            body,
            is_async,
        })
    }

    fn block(&self, stmts: Vec<ast::Stmt>) -> ast::Block {
        ast::Block {
            stmts,
            span: self.span,
        }
    }

    fn call(&self, held: &[ast::Expr]) -> ast::Expr {
        if self.method == "finally" {
            let given = self.callback(held, 0, None);
            let settled = super::promise_tuple::promise_call("resolve", &given);
            let object = Box::new(held[0].clone());
            let member = self.expr(E::Member {
                object,
                prop: self.ident("finally"),
                optional: false,
            });
            return self.expr(E::Call {
                callee: Box::new(member),
                type_args: vec![],
                args: vec![self.arrow(ast::ArrowBody::Expr(Box::new(settled)), false)],
                optional: false,
            });
        }
        let awaited = self.expr(E::Await(Box::new(held[0].clone())));
        let give = |e: ast::Expr| self.stmt(S::Return(Some(e)));
        let on_reason = |i: usize| {
            let reason = self.expr(E::Cast {
                expr: Box::new(self.name(REASON)),
                ty: Box::new(ast::TypeExpr {
                    kind: ast::TypeExprKind::Named {
                        path: vec![self.ident(REASON)],
                        args: vec![],
                    },
                    span: self.span,
                }),
            });
            let pattern = ast::Pattern {
                id: ast::NodeId(u32::MAX),
                kind: ast::PatternKind::Ident(self.ident(REASON)),
                span: self.span,
            };
            (
                Some(Box::new(pattern)),
                self.block(vec![give(self.callback(held, i, Some(reason)))]),
            )
        };
        let guarded = |tried: ast::Stmt, i: usize| match self.rejects {
            true => self.stmt(S::Try {
                body: Box::new(self.block(vec![tried])),
                catch: Some(on_reason(i)),
                finally: None,
            }),
            false => tried,
        };
        let stmts = if self.method == "catch" {
            vec![guarded(give(awaited), 0)]
        } else {
            // The value in a variable, outside the `try`: what `f` throws isn't `g`'s.
            let (read, then) = match self.void {
                true => (
                    vec![self.stmt(S::Expr(awaited))],
                    self.callback(held, 0, None),
                ),
                false => {
                    let decl = ast::VarDecl {
                        kind: ast::VarKind::Let,
                        pattern: ast::Pattern {
                            id: ast::NodeId(u32::MAX),
                            kind: ast::PatternKind::Ident(self.ident(VALUE)),
                            span: self.span,
                        },
                        ty: None,
                        init: None,
                        span: self.span,
                        c_const: false,
                        c_global: None,
                    };
                    let assign = self.expr(E::Assign {
                        op: None,
                        target: Box::new(self.name(VALUE)),
                        value: Box::new(awaited),
                    });
                    (
                        vec![
                            self.stmt(S::Var(Box::new(decl))),
                            self.stmt(S::Expr(assign)),
                        ],
                        self.callback(held, 0, Some(self.name(VALUE))),
                    )
                }
            };
            let mut stmts = read;
            if self.takes.len() == 2 {
                let last = stmts.pop().expect("ICE: the promise is awaited");
                stmts.push(guarded(last, 1));
            }
            stmts.push(give(then));
            stmts
        };
        let run = self.arrow(ast::ArrowBody::Block(Box::new(self.block(stmts))), true);
        self.expr(E::Call {
            callee: Box::new(run),
            type_args: vec![],
            args: vec![],
            optional: false,
        })
    }
}
