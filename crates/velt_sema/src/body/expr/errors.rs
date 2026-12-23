//! Errors: `throw e` and `try { } catch (e) { } finally { }`.
//!
//! A `catch` variable's type is the union of everything its `try` body can throw (direct
//! `throw`s and calls of throwing functions, whose bodies are checked on demand; see
//! `crate::throws`), so it is narrowed with `instanceof` / `switch` like any union; `never`
//! when nothing can throw. Without a `catch`, the body's throws propagate outward.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind, Want};
use crate::defs::ThrowSrc;
use crate::hir::{self, DefId, ExprKind as H, LocalId, StmtKind as S, TyId, TyKind};
use crate::throws::ThrowCheck;

impl FnCx<'_, '_> {
    pub(crate) fn throw_expr(&mut self, e: &ast::Expr, span: Span) -> hir::Expr {
        // `throw null` (or `undefined`), which no type of its own holds: an `unknown` value, as
        // a `catch` variable is in TypeScript (#1971).
        let exp = match &super::assign_paths::strip_parens(e).kind {
            ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) => {
                let unknown = self.cx.any.map(|d| d.unknown);
                unknown.map(|u| self.cx.ty.intern(hir::TyKind::Dyn(u, vec![])))
            }
            _ => None,
        };
        let h = self.expr(e, exp, Want::Move);
        if h.ty == self.cx.ty.unit {
            self.cx.err("cannot throw a `void` value", h.span);
        }
        // Rethrowing a `catch` variable whose `try` cannot throw throws nothing.
        if h.ty != self.cx.ty.never {
            self.throw_src(ThrowSrc::Direct(h.ty, span));
        }
        self.rethrown_srcs(&h);
        self.mk(H::Throw(Box::new(h)), self.cx.ty.never, span)
    }

    pub(crate) fn try_stmt(
        &mut self,
        body: &ast::Block,
        catch: Option<&(Option<ast::Pattern>, ast::Block)>,
        finally: Option<&ast::Block>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.f.tries.push(vec![]);
        let catches = u32::from(catch.is_some());
        self.f.catch_depth += catches;
        let (any_calls, faults) = (self.f.any_calls, self.f.frozen_faults);
        let (casts, reads) = (self.f.cast_faults, self.f.any_reads);
        let json_calls = self.f.json_calls;
        let (outer, before) = (self.f.locals.len(), self.narrow_state());
        if catch.is_some() {
            self.open_try_kept(outer, before.clone());
        }
        let try_off = self.f.any_try_off;
        if catch.is_some() {
            let off = &self.cx.fn_sites.seeds.any_calls_off_in;
            self.f.any_try_off = off.contains(&body.span);
        }
        let b = self.block(body);
        self.f.any_try_off = try_off;
        if catch.is_some() {
            self.close_try_kept();
        }
        // A member read may meet a view of a nothing (`null!` in a `Foo` slot), whose
        // `TypeError` lowering throws to this `catch` as it does for a call through `any`; so may
        // a read by a key through `any` (`x[k]` of a `null`).
        let called_any = self.f.any_calls != any_calls;
        let read_any = self.f.any_reads != reads;
        let calls_any = called_any || read_any || super::catch_any::reads_member(body);
        // A write of a frozen value raises its `TypeError` the same way (`emit_fault`); the
        // writes it guards (a member's or an element's) don't make the `try` any less plain.
        let frozen = self.f.frozen_faults != faults;
        let fault_defs = (frozen && !called_any).then(|| self.frozen_fault_defs());
        // A conversion out of `any` that may fail raises its `TypeError` the same way (#4712).
        let faulted = frozen || self.f.cast_faults != casts;
        let plain = |cx: &mut Self| {
            let closures = super::catch_any::plain_try(
                &b,
                outer,
                cx.cx.ty.never,
                fault_defs.as_deref(),
                cx.f.json_calls != json_calls,
                &|l| cx.late_local(l),
            );
            closures.is_some_and(|ds| ds.into_iter().all(|d| cx.keeps_outer(d)))
        };
        let calls_any = match calls_any || faulted {
            false => super::catch_any::AnyTry::No,
            true if super::catch_kept::only_lost(&before, &self.narrow_state()) && plain(self) => {
                super::catch_any::AnyTry::Plain
            }
            true => super::catch_any::AnyTry::Changes,
        };
        self.f.catch_depth -= catches;
        let srcs = self.f.tries.pop().expect("ICE: try stack");
        // A `try` of a `using` declaration's desugaring (`body/using.rs`) whose body throws
        // nothing has no handler: its dead `throw new SuppressedError(…)` would count as one of
        // the function's errors.
        let dead =
            catch.is_some() && self.f.using_tries.contains(&span) && self.catches_nothing(&srcs);
        let c = match catch.filter(|_| !dead) {
            Some((pat, blk)) => {
                // Only a call through `any` or a runtime fault widens a typed `catch` (#4690).
                let widens = called_any || faulted;
                let calls = (calls_any, widens, self.f.json_calls != json_calls);
                Some(self.catch_clause(srcs, pat.as_ref(), blk, calls, span))
            }
            None => {
                srcs.into_iter().for_each(|s| self.throw_src(s));
                None
            }
        };
        let fin = finally.map(|f| self.finally_block(f));
        let kind = S::Try {
            body: b,
            catch: c,
            finally: fin,
        };
        Self::push(out, kind, span);
    }

    /// `catch (e) { ... }`: `e` has the union of what `srcs` throw. A binding-less `catch`
    /// still gets a local when something is caught (lowering stores the error there). `widens`: the
    /// `try` calls through `any` or faults; `json`: it calls `JSON.stringify`.
    fn catch_clause(
        &mut self,
        srcs: Vec<ThrowSrc>,
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        (calls_any, widens, json): (super::catch_any::AnyTry, bool, bool),
        span: Span,
    ) -> (Option<LocalId>, hir::Block) {
        let ety = self.catch_type(srcs.clone(), span);
        let calls = (calls_any, widens, json);
        let ety = self.not_fn_catch_type(ety, calls, pat, blk, &srcs, span);
        let ety = self.proxy_call_catch_type(ety, &srcs, calls_any);
        self.handler(srcs, pat, blk, ety, span)
    }

    /// A `catch` clause's variable `pat` of type `ety` declared, and its body `blk` checked.
    pub(super) fn handler(
        &mut self,
        srcs: Vec<ThrowSrc>,
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        ety: TyId,
        span: Span,
    ) -> (Option<LocalId>, hir::Block) {
        self.push_scope_until(blk.span.hi);
        let local = match pat.map(|p| (&p.kind, p.span)) {
            Some((ast::PatternKind::Ident(n), _)) => {
                let l = self.declare_local(n, ety, LocalKind::Const);
                if only_rethrown(blk, &n.name) {
                    self.f.caught.push((l, srcs));
                }
                if self.cx.any_type() == Some(ety)
                    && (self.cx.any_calls_flagged() || self.cx.fn_sites.any_now.live)
                {
                    self.f.any_caught.push(l);
                }
                Some(l)
            }
            Some((_, pspan)) => {
                self.cx
                    .err("destructuring a caught value is not supported yet", pspan);
                None
            }
            None if ety != self.cx.ty.never => {
                let n = ast::Ident {
                    name: "<caught>".into(),
                    span,
                };
                Some(self.declare_local(&n, ety, LocalKind::Const))
            }
            None => None,
        };
        let hb = self.block(blk);
        self.pop_scope();
        (local, hb)
    }

    /// `throw e` of a `catch` variable `e` used only that way (so never narrowed: its type is
    /// what the `try` body throws, whatever the sets are in this check): besides the type of
    /// `e` (what the body was known to throw when it was checked), it throws what the body's
    /// sources throw in the final inference. The two agree once inference is done (the `catch`
    /// type is checked against it); while the error types of function types written without
    /// `throws` grow, this carries what a call through one throws on to the function types the
    /// rethrowing closure is stored into within one check, instead of one more check of the
    /// program per closure in a chain of them (`throws::fn_types`).
    fn rethrown_srcs(&mut self, h: &hir::Expr) {
        let H::Local(l, _) = &h.kind else {
            return;
        };
        let found = (self.f.caught.iter()).find(|(c, _)| c == l);
        let Some((_, srcs)) = found.cloned() else {
            return;
        };
        srcs.into_iter().for_each(|s| self.throw_src(s));
    }

    /// Do `srcs` throw nothing, as known now?
    fn catches_nothing(&mut self, srcs: &[ThrowSrc]) -> bool {
        let t = crate::throws::srcs_now(self.cx, srcs);
        let t = self.cx.assume_vars_known(t);
        t.is_none_or(|t| t == self.cx.ty.never)
    }

    /// A synchronous function value takes the error type the context expects when it throws
    /// less (lowering's function-value thunk converts its errors); the final error type of `d`
    /// is checked against the one used here.
    pub(super) fn fn_value_errors(
        &mut self,
        d: DefId,
        args: &[TyId],
        ty: TyId,
        exp: Option<TyId>,
        span: Span,
    ) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(ty).clone()
        else {
            return ty;
        };
        let wanted = match self.hint(exp).map(|e| self.cx.ty.kind(e).clone()) {
            Some(TyKind::FnPtr { throws: t, .. }) if !self.cx.ty.has_error(t) => Some(t),
            _ => None,
        };
        let never = self.cx.ty.never;
        let fits = |s: &mut Self, w: TyId| {
            let (w, t) = (s.cx.canon_error(Some(w)), s.cx.canon_error(Some(throws)));
            s.cx.error_outside(w, t).is_none()
        };
        let is_generator = self.is_generator_fn(d);
        let is_async = self.cx.fn_info(d).is_async || is_generator;
        let throws = match wanted {
            Some(w) if !is_async && fits(self, w) => w,
            _ => throws,
        };
        let observed = if is_generator {
            self.cx
                .generator_result(ret)
                .and_then(|(_, a)| a.get(1).copied())
        } else if is_async {
            self.cx.ty.promise_error(ret)
        } else {
            Some(throws)
        };
        self.throw_check(crate::throws::ThrowCheck {
            srcs: vec![crate::defs::ThrowSrc::Call(d, args.to_vec(), span)],
            observed: observed.filter(|t| *t != never),
            exact: is_async,
            span,
        });
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// Defer `check`, of a type this body gives something from what `check.srcs` throw as known
    /// now (a `catch` variable's, the `E` of a call's `Promise<T, E>`, a function value's). std's
    /// unit keeps those sources with the body: a program may make them throw more
    /// (`throws::std_callers`).
    pub(crate) fn throw_check(&mut self, check: ThrowCheck) {
        if let (crate::units::Stage::Std, Some(d)) = (self.cx.units_stage, self.body_def) {
            let mut srcs = (check.srcs.iter())
                .filter(|s| !matches!(s, ThrowSrc::Direct(..)))
                .peekable();
            if srcs.peek().is_some() {
                let typed = &mut self.cx.unit_sums.typed_throws;
                typed.entry(d).or_default().extend(srcs.cloned());
            }
        }
        self.cx.throw_checks.push(check);
    }

    /// The union of what `srcs` throw (`never` when nothing), re-checked after inference.
    pub(super) fn catch_type(&mut self, srcs: Vec<ThrowSrc>, span: Span) -> TyId {
        let t = crate::body::returns::srcs_now(self.cx, &srcs);
        // The error-set variables in it have the sets known now (`throws::var_known`).
        let t = self.cx.assume_vars_known(t);
        self.throw_check(ThrowCheck {
            srcs,
            observed: t,
            exact: false,
            span,
        });
        t.unwrap_or(self.cx.ty.never)
    }
}

/// Is every use of the name `name` in `blk` the operand of a `throw` statement (`throw e;`)? A
/// variable used only so is never narrowed or read. Uses of another variable of that name
/// count too (they only make the answer `false`), and nested functions are searched as well.
fn only_rethrown(blk: &ast::Block, name: &str) -> bool {
    struct Uses<'n> {
        name: &'n str,
        uses: usize,
        thrown: usize,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Uses<'_> {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            if let ast::StmtKind::Throw(e) = &s.kind {
                if matches!(&e.kind, ast::ExprKind::Ident(i) if i.name == self.name) {
                    self.thrown += 1;
                }
            }
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            if matches!(&e.kind, ast::ExprKind::Ident(i) if i.name == self.name) {
                self.uses += 1;
            }
        }
    }
    let wrapped = ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Arrow {
            type_params: vec![],
            params: vec![],
            ret: None,
            throws: None,
            body: ast::ArrowBody::Block(blk.clone()),
            is_async: false,
        },
        span: blk.span,
    };
    let mut u = Uses {
        name,
        uses: 0,
        thrown: 0,
    };
    velt_syntax::visit::walk_expr(&wrapped, &mut u);
    u.uses == u.thrown
}
