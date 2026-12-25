//! A function value refused only for a typed proxy's trap errors (#4396). A function that reads
//! a field of a value that may be a typed proxy throws what the program's `get` and `set` traps
//! throw (`FnCx::proxy_field_src`). Passed where a function type allows no throw (a named
//! comparator given to `sort`), it is not refused: it converts inside an adapter that calls it
//! and ends the process with a trap's error as uncaught there, as before #4396, while the
//! function keeps its errors everywhere else (a caller's `catch` takes them). So these errors
//! are never a compile error, and the program is checked once (again for a sort's comparator
//! with an error of its own: [`FnCx::sort_cmp_throws`]).
//!
//! Only when every error the function may throw is one a trap throws, and the function type
//! allows none: a function that throws another error, or a type that allows some, is refused as
//! before. A function that throws an error of a class a trap also throws, itself, counts as
//! throwing a trap's error: at such a use its error ends the process too.

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::callback_wrap::{wrapper, Arg, Plan, Shape};
use crate::body::{FnCx, Frame, LocalKind};
use crate::hir::{self, ExprKind as H, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The errors of function type `from` when converting it to `to` is refused only for what
    /// the program's traps throw (module docs): `to` allows no error, `from` returns no promise,
    /// and each error of `from` is one a `get` or `set` trap throws, as known now.
    pub(super) fn trap_errors_only(&mut self, from: TyId, to: TyId) -> Option<TyId> {
        let never = self.cx.ty.never;
        let (TyKind::FnPtr { ret, throws: e, .. }, TyKind::FnPtr { throws: f, .. }) =
            (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone())
        else {
            return None;
        };
        let promise = matches!(self.cx.ty.kind(ret), TyKind::Promise(..));
        // One written without `throws` takes the error instead: its errors are inferred. In the
        // last check it takes no more: the function is refused, not ended here without a message.
        if f != never || e == never || promise || self.cx.infers_its_errors(to) {
            return None;
        }
        self.only_trap_errors(e).then_some(e)
    }

    /// Is every error of `e` one a typed proxy's `get` or `set` trap throws, as known now, in a
    /// program whose reads count them?
    fn only_trap_errors(&mut self, e: TyId) -> bool {
        if self.cx.fn_sites.seeds.proxy_fields_off || !self.program_has_traps() {
            return false;
        }
        let traps = self.trap_errors();
        traps.is_some() && self.cx.error_outside(traps, Some(e)).is_none()
    }

    /// The function at `span`, about to get an adapter, throws `err`: a sort's comparator that
    /// throws an error of its own sorts as one that may throw instead, in the next check
    /// (`Ctx::throwing_sort_found`), so that a `catch` around the sort takes it, as in a program
    /// without a proxy (#5909). An error is its own where the traps' errors only hold it because
    /// one of theirs is an `any`: another type than theirs, or the `any` of a call through `any`.
    /// What a trap throws in a comparator still ends the process: a sort whose comparator may
    /// throw takes more than twice the instructions, and any that reads a field may.
    ///
    /// True when this check is dropped for the next one, which gets no adapter: std's code of
    /// one loads the executor, which would stay in a program that runs nothing on it.
    pub(super) fn sort_cmp_throws(&mut self, span: Span, err: TyId) -> bool {
        let any = self.cx.any_type();
        let traps = self.trap_errors();
        let theirs = traps.map(|t| self.cx.error_members(t)).unwrap_or_default();
        let errs = self.cx.error_members(err);
        let own = (errs.into_iter()).any(|m| match Some(m) == any {
            true => self.cx.any_calls_now(),
            false => !theirs.contains(&m),
        });
        own && self.cx.throwing_sort_found(span)
    }

    /// Does a closure checked against function type `exp`, of errors `throws`, keep what the `get`
    /// and `set` traps throw in it (`Frame::proxy_kept`)? Not where `exp` infers its errors, nor
    /// where `throws` holds the traps', as one inferred does once a check before found them.
    pub(super) fn keeps_trap_errors(&mut self, exp: Option<TyId>, throws: Option<TyId>) -> bool {
        if throws.is_none() || exp.is_some_and(|t| self.cx.infers_any_error(t)) {
            return false;
        }
        let traps = self.trap_errors();
        traps.is_none() || self.cx.error_outside(throws, traps).is_some()
    }

    /// What the program's `get` and `set` traps throw, as known now.
    fn trap_errors(&mut self) -> Option<TyId> {
        let mut traps = None;
        for i in [hir::Intrinsic::AnyGet, hir::Intrinsic::AnySet] {
            if let Some(m) = self.proxy_trap_method(i) {
                let t = crate::throws::throws_now(self.cx, m, &[]);
                traps = self.cx.join_errors(traps, t);
            }
        }
        for trap in super::proxy_refusals::REFUSING {
            let t = self.refusal_error(trap);
            traps = self.cx.join_errors(traps, t);
        }
        traps
    }

    /// A closure whose error type is the expected function type's (`declared`), which allows
    /// none, and whose body (`frame`) throws only a trap's errors: a wrapper arrow
    /// `(a, b) => byRank(a, b)` passed as a comparator. Typed by what its body throws instead,
    /// so that its conversion to the expected type goes through the adapter
    /// ([`Self::adapt_trap_uncaught`]). Any other closure keeps the expected type's, and so does
    /// one checked against a type `exp` written without `throws`, which takes the errors (or, in the
    /// last check, is refused for them: `Ctx::infers_its_errors`), and one
    /// that throws the `any` of a call through `any`: lowering ends the process with it where it
    /// is thrown (`throws::any_calls`), and a wrapper would hide the closure from the checks of
    /// what it does under a lock (`Mutex.with`) and make it own what it only borrows.
    pub(super) fn trap_only_closure(
        &mut self,
        declared: Option<TyId>,
        exp: Option<TyId>,
        frame: &Frame,
    ) -> bool {
        if declared != Some(self.cx.ty.never) || exp.is_some_and(|t| self.cx.infers_its_errors(t)) {
            return false;
        }
        match self.body_error_now(frame) {
            Some(e) if self.cx.any_calls_flagged() && self.cx.any_type() == Some(e) => false,
            Some(e) if e != self.cx.ty.never => self.only_trap_errors(e),
            _ => false,
        }
    }

    /// Function value `h`, whose errors `err` are all a trap's ([`Self::trap_errors_only`]), as
    /// function type `exp` inside an adapter: `{ const f = h; const u = trapUncaught<err>;
    /// (p…) => { try { return f(p…); } catch (e) { u(e); } } }`, the arrow checked against `exp`.
    /// std's `trapUncaught` (std/prelude/promise.velt) reports the error as uncaught and exits.
    pub(super) fn adapt_trap_uncaught(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        err: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.sort_cmp_throws(h.span, err) {
            return Ok(hir::Expr { ty: exp, ..h });
        }
        let TyKind::FnPtr {
            params, rest, ret, ..
        } = self.cx.ty.kind(exp).clone()
        else {
            return Err(h);
        };
        let Some(uncaught) = self.cx.prelude_fn("trapUncaught") else {
            return Err(h);
        };
        let shape = Shape::of(params.len(), rest);
        // A function taking fewer parameters than `exp` gets the first ones (#943).
        let plan = match self.cx.ty.kind(h.ty) {
            TyKind::FnPtr {
                params: own,
                rest: false,
                ..
            } if own.len() < shape.fixed => Plan::one((0..own.len()).map(Arg::Param).collect()),
            _ => shape.same(),
        };
        let span = h.span;
        let n = self.f.locals.len();
        let ident = |name: String| ast::Ident { name, span };
        let (f_name, u_name, e_name) = (
            ident(format!("#trapped{n}")),
            ident(format!("#uncaught{n}")),
            ident(format!("#trapError{n}")),
        );
        self.push_scope();
        let f_local = self.declare_local(&f_name, h.ty, LocalKind::Const);
        self.note_adapted(f_local, &h, span);
        let u_ty = self.cx.ty.fn_ptr(vec![err], self.cx.ty.never);
        let u_local = self.declare_local(&u_name, u_ty, LocalKind::Const);
        let arrow = wrapper(
            synth(ast::ExprKind::Ident(f_name), span),
            shape,
            &plan,
            false,
            span,
        );
        let arrow = in_trap_try(arrow, ret == self.cx.ty.unit, u_name, e_name, span);
        let mut w = self.closure(&arrow, Some(exp), true);
        self.mark_converts(&mut w, h.ty, exp);
        self.mark_wraps(&mut w, hir::FnWrapped::Local(f_local));
        self.pop_scope();
        let mut h = h;
        self.force_move(&mut h);
        let u = self.mk(H::FnRef(uncaught, vec![err]), u_ty, span);
        let ty = w.ty;
        let let_ = |local, init| hir::Stmt {
            kind: hir::StmtKind::Let {
                local,
                init: Some(init),
            },
            span,
        };
        let block = hir::Block {
            stmts: vec![let_(f_local, h), let_(u_local, u)],
            value: Some(Box::new(w)),
            span,
        };
        Ok(self.mk(H::Block(block), ty, span))
    }

    /// The prelude `Proxy`'s method that runs the trap of intrinsic `i` (`AnyGet`: `get`).
    pub(crate) fn proxy_trap_method(&self, i: hir::Intrinsic) -> Option<hir::DefId> {
        let name = Self::proxy_method_of(i).filter(|_| self.uses_proxy())?;
        let p = self.cx.prelude_adt("Proxy")?;
        let a = self.cx.adt(p)?;
        a.methods.get(name).filter(|m| !m.is_static).map(|m| m.def)
    }
}

/// The wrapper arrow `(p…) => f(p…)` as `(p…) => { try { return f(p…); } catch (e) { u(e); } }`
/// (`f(p…);` in the `try` when the function returns nothing).
fn in_trap_try(
    arrow: ast::Expr,
    void: bool,
    u: ast::Ident,
    e: ast::Ident,
    span: Span,
) -> ast::Expr {
    let mut arrow = arrow;
    if let ast::ExprKind::Arrow { body, .. } = &mut arrow.kind {
        if let ast::ArrowBody::Expr(call) = body {
            let call = (**call).clone();
            let stmt = |kind| ast::Stmt { kind, span };
            let tried = match void {
                true => stmt(ast::StmtKind::Expr(call)),
                false => stmt(ast::StmtKind::Return(Some(call))),
            };
            let report = synth(
                ast::ExprKind::Call {
                    callee: Box::new(synth(ast::ExprKind::Ident(u), span)),
                    type_args: vec![],
                    args: vec![synth(ast::ExprKind::Ident(e.clone()), span)],
                    optional: false,
                },
                span,
            );
            let pattern = ast::Pattern {
                id: ast::NodeId(u32::MAX),
                kind: ast::PatternKind::Ident(e),
                span,
            };
            let block = |stmts| ast::Block { stmts, span };
            *body = ast::ArrowBody::Block(block(vec![stmt(ast::StmtKind::Try {
                body: block(vec![tried]),
                catch: Some((
                    Some(Box::new(pattern)),
                    block(vec![stmt(ast::StmtKind::Expr(report))]),
                )),
                finally: None,
            })]));
        }
    }
    arrow
}
