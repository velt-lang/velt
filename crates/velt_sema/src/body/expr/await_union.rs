//! `await x` where `x` is a union with promise members (`Resp | Promise<Resp, E>`, the result of
//! a sync-or-async callback) or a promise that may be missing: as in JS a promise is awaited and
//! any other value is the result as it is, after one step. The result type is the union of the
//! promises' payloads and the other members, with the nothings of `x`: a `Promise<void> | null`
//! gives `null | undefined`. Lowered as a `match` on `x`.

use velt_common::Span;

use super::super::LocalKind;
use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H, Nothing, PatKind as P, TyId, UseMode};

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
        // The nothings of `x`, and the `undefined` a `void` promise gives.
        let mut nothing = self.cx.ty.nothing_of(sty);
        let mut values = vec![];
        for m in &members {
            let v = self.cx.ty.promise_payload(*m).unwrap_or(*m);
            if v == unit {
                nothing = Some(nothing.map_or(Nothing::Undefined, |n| n.join(Nothing::Undefined)));
            } else if v != never {
                values.push(v);
            }
        }
        let ret = match (values.is_empty(), nothing) {
            (true, None | Some(Nothing::Undefined)) => unit,
            (true, Some(n)) => self.type_or_nothing(never, n),
            (false, _) => {
                let t = self.cx.union_of(&values, false, span);
                nothing.map_or(t, |n| self.type_or_nothing(t, n))
            }
        };
        Some((def, members, ret))
    }

    /// `await h` where `h` is a union with a promise member or a promise that may be missing;
    /// another value as it is.
    pub(crate) fn await_maybe_promise(&mut self, h: hir::Expr) -> hir::Expr {
        let span = h.span;
        self.await_union_with(h, true, span, &mut |s, read, p| s.awaiting(read, p, span))
            .unwrap_or_else(|h| h)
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
        let mut arms = vec![];
        for n in (self.cx.ty.nothing_of(sty).into_iter()).flat_map(Nothing::each) {
            let body = self.nothing_beside(n, ret, span);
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
            } else {
                self.beside_nothing(value, ret)
            };
            let step = step && self.cx.ty.promise_payload(*m).is_none();
            let body = self.after_step(step, body, span);
            // An `R` may hold a promise too (param_promise.rs).
            let body = match self.promise_in_param(b, *m, span) {
                Some(held) => {
                    let m = *m;
                    let mut awaited = |s: &mut Self, p| {
                        let v = on_promise(s, p, m);
                        s.beside_nothing(v, ret)
                    };
                    self.if_promise(held, &mut awaited, body, ret)
                }
                None => body,
            };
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
    pub(super) fn after_step(&mut self, step: bool, body: hir::Expr, span: Span) -> hir::Expr {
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
