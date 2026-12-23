//! `await x` where `x` is a union with promise members (`Resp | Promise<Resp, E>`, the result of
//! a sync-or-async callback) or a promise that may be missing: as in JS a promise is awaited and
//! any other value is the result as it is, after one step. The result type is the union of the
//! promises' payloads and the other members (`void` payloads and `null` together give `void`),
//! with the nothings of `x`. Lowered as a `match` on `x`.

use velt_common::Span;

use super::super::LocalKind;
use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H, PatKind as P, TyId, UseMode};

impl FnCx<'_, '_> {
    /// What `await` gives for a value of type `sty`, a union with a promise member or a promise
    /// that may be missing; `None` for another type.
    pub(crate) fn awaited_union(&mut self, sty: TyId, span: Span) -> Option<TyId> {
        self.awaited_members(sty, span).map(|(.., ret)| ret)
    }

    /// [`Self::awaited_union`] with the union (`None`: one promise that may be missing) and its
    /// members.
    fn awaited_members(
        &mut self,
        sty: TyId,
        span: Span,
    ) -> Option<(Option<DefId>, Vec<TyId>, TyId)> {
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        // `Promise<T> | null` is an optional promise, not a union: one member, no variant.
        let (def, members) = match self.cx.union_def(inner) {
            Some((def, _)) => (Some(def), self.cx.union_members(inner)?),
            None if inner != sty && self.cx.ty.promise_payload(inner).is_some() => {
                (None, vec![inner])
            }
            None => return None,
        };
        if !members
            .iter()
            .any(|m| self.cx.ty.promise_payload(*m).is_some())
        {
            return None;
        }
        let (unit, never) = (self.cx.ty.unit, self.cx.ty.never);
        let mut nullable = inner != sty;
        // The result's nothing: `undefined` for an optional promise read as `undefined` (a
        // `Record` or `Map` lookup) and for a `void` payload, as in Node.
        let mut has_null = self.cx.ty.nothing_of(sty).is_some_and(|n| n.has_null());
        let mut values = vec![];
        for m in &members {
            let v = self.cx.ty.promise_payload(*m).unwrap_or(*m);
            if self.cx.ty.nothing_of(v).is_some_and(|n| n.has_null()) {
                has_null = true;
            }
            if v == unit {
                nullable = true;
            } else if v != never {
                values.push(v);
            }
        }
        if values.is_empty() {
            return Some((def, members, unit));
        }
        let t = self.cx.union_of(&values, nullable, span);
        let ret = match *self.cx.ty.kind(t) {
            // `null` and `undefined` stay apart, as in Node.
            _ if self.is_three_state(sty) && self.cx.dynamic(t).is_none() => {
                let core = self.present_payload(t).unwrap_or(t);
                self.cx.ty.option_of(core, hir::Nothing::Both)
            }
            hir::TyKind::Option(p, hir::Nothing::Null) if !has_null => {
                self.cx.ty.option_of(p, hir::Nothing::Undefined)
            }
            _ => t,
        };
        Some((def, members, ret))
    }

    /// The awaited value of `h`, or `Err(h)` when `h` is not a union with a promise member;
    /// `on_promise` gives the value of an arm whose member is a promise (`read`, settling with
    /// the payload type given): `Await(read)`, or a never-typed expression for a promise an async
    /// function adopts (`tasks.rs`). `step`: another value takes a step first, as `await 5` does
    /// (not a value returned: `return 5` takes none).
    pub(super) fn await_union_with(
        &mut self,
        h: hir::Expr,
        step: bool,
        span: Span,
        on_promise: &mut dyn FnMut(&mut Self, hir::Expr, hir::TyId) -> hir::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        let sty = h.ty;
        let Some((def, members, ret)) = self.awaited_members(sty, span) else {
            return Err(h);
        };
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        let (unit, never) = (self.cx.ty.unit, self.cx.ty.never);
        for m in &members {
            if let Some(e) = self.cx.ty.promise_error(*m).filter(|e| *e != never) {
                self.throw_src(crate::defs::ThrowSrc::Direct(e, span));
            }
        }
        let unit_expr = |s: &mut Self| {
            let block = hir::Block {
                stmts: vec![],
                value: None,
                span,
            };
            s.mk(H::Block(block), unit, span)
        };
        // The result where there is no value: `unknown | undefined` is `unknown`, which holds the
        // dynamic one.
        let nothing = |s: &mut Self, n: hir::Nothing| match s.cx.dynamic(ret) {
            Some(_) => s.dynamic_nothing(n, ret, span),
            None => s.nothing_value(n, ret, span),
        };
        let absent = match self.cx.ty.nothing_of(sty) {
            Some(hir::Nothing::Both) => vec![hir::Nothing::Null, hir::Nothing::Undefined],
            Some(n) => vec![n],
            None => vec![],
        };
        let mut arms = vec![];
        for n in absent {
            let body = if ret == unit {
                unit_expr(self)
            } else {
                nothing(self, n)
            };
            let body = self.after_step(step, body, span);
            arms.push(hir::Arm {
                pat: self.one_nothing_pat(n, sty, span),
                guard: None,
                body,
            });
        }
        for (v, m) in members.iter().enumerate() {
            let mode = if self.cx.is_copy(*m) {
                UseMode::Copy
            } else {
                UseMode::Move
            };
            let b = self.new_local("<awaited>", *m, false, span, LocalKind::Bind);
            let bind = self.pat(P::Binding(b, mode), *m, span);
            let mut pat = match def {
                Some(def) => self.pat(
                    P::Variant {
                        def,
                        variant: v as u32,
                        args: vec![bind],
                    },
                    inner,
                    span,
                ),
                None => bind,
            };
            if inner != sty {
                pat = self.present_pat(pat, sty, span);
            }
            let read = self.mk(H::Local(b, mode), *m, span);
            let (value, vty) = match self.cx.ty.promise_payload(*m) {
                Some(p) => {
                    let value = on_promise(self, read, p);
                    let vty = value.ty;
                    (value, vty)
                }
                None => (read, *m),
            };
            let body = if ret == unit {
                if vty == unit {
                    value
                } else {
                    let stmt = hir::Stmt {
                        kind: hir::StmtKind::Expr(value),
                        span,
                    };
                    let block = hir::Block {
                        stmts: vec![stmt],
                        value: None,
                        span,
                    };
                    self.mk(H::Block(block), unit, span)
                }
            } else if vty == unit {
                let stmt = hir::Stmt {
                    kind: hir::StmtKind::Expr(value),
                    span,
                };
                let null = nothing(self, hir::Nothing::Undefined);
                let block = hir::Block {
                    stmts: vec![stmt],
                    value: Some(Box::new(null)),
                    span,
                };
                self.mk(H::Block(block), ret, span)
            } else {
                self.coerce(value, ret)
            };
            let step = step && self.cx.ty.promise_payload(*m).is_none();
            let body = self.after_step(step, body, span);
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        let kind = H::Match {
            scrutinee: Box::new(h),
            arms,
        };
        Ok(self.mk(kind, ret, span))
    }

    /// `{ await Promise.resolve(); body }` where `step`.
    fn after_step(&mut self, step: bool, body: hir::Expr, span: Span) -> hir::Expr {
        if !step {
            return body;
        }
        let ty = body.ty;
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Expr(self.await_step(span)),
            span,
        };
        let block = hir::Block {
            stmts: vec![stmt],
            value: Some(Box::new(body)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }
}
