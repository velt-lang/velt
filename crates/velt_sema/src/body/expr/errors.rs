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
use crate::hir::{self, ExprKind as H, LocalId, StmtKind as S, TyId};
use crate::throws::ThrowCheck;

mod untested;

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
        let h = self.thrown_value(h, span);
        if h.ty == self.cx.ty.unit {
            self.cx.err("cannot throw a `void` value", h.span);
        }
        // Rethrowing a `catch` variable whose `try` cannot throw throws nothing.
        if h.ty != self.cx.ty.never && !self.keeps_set(&h) {
            if let Some(t) = self.beyond_faults(e, h.ty, span) {
                self.throw_src(ThrowSrc::Direct(t, span));
                if matches!(h.kind, H::New { .. }) && self.is_plain_error(h.ty) {
                    let never = self.cx.ty.never;
                    self.throw_src(crate::throws::own_clauses::mark(never, span));
                }
            }
        }
        self.rethrown_srcs(&h);
        self.mk(H::Throw(Box::new(h)), self.cx.ty.never, span)
    }

    /// Is `h` a `catch` variable that reads as the common error type, whose set is kept beside it?
    fn keeps_set(&mut self, h: &hir::Expr) -> bool {
        let H::Local(l, _) = &h.kind else {
            return false;
        };
        crate::throws::common::common().keep
            && self.cx.is_common_error(h.ty)
            && self.f.caught.iter().any(|(c, _, only)| c == l && *only)
    }

    pub(crate) fn try_stmt(
        &mut self,
        body: &ast::Block,
        catch: Option<&(Option<ast::Pattern>, ast::Block)>,
        finally: Option<&ast::Block>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.f.try_depth += 1;
        self.try_parts(body, catch, finally, span, out);
        self.f.try_depth -= 1;
    }

    fn try_parts(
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
        self.cx.refusal_and_catch.1 |= catches > 0 && !self.cx.scopes[self.module].is_std;
        let (any_calls, faults) = (self.f.any_calls, self.f.frozen_faults);
        let (casts, reads, pairs) = (self.f.cast_faults, self.f.any_reads, self.f.pair_reads);
        let ranges = self.f.range_faults;
        let json_calls = self.f.json_calls;
        let (outer, before) = (self.f.locals.len(), self.narrow_state());
        if catch.is_some() {
            self.open_try_kept(outer, before.clone());
        }
        let (try_off, off_seen) = (self.f.any_try_off, self.f.any_off_seen);
        if catch.is_some() {
            let off = &self.cx.fn_sites.seeds.any_calls_off_in;
            self.f.any_try_off = off.contains(&body.span);
            self.f.any_off_seen = false;
        }
        let b = self.block(body);
        self.f.any_try_off = try_off;
        if catch.is_some() {
            if std::mem::replace(&mut self.f.any_off_seen, off_seen) {
                self.cx.note_place(|p| p.catches_off.push(span));
            }
            self.close_try_kept();
        }
        // A member read may meet a view of a nothing (`null!` in a `Foo` slot), whose
        // `TypeError` lowering throws to this `catch` as it does for a call through `any`; so may
        // a read by a key through `any` (`x[k]` of a `null`).
        let called_any = self.f.any_calls != any_calls;
        let read_any = self.f.any_reads != reads;
        let calls_any = called_any
            || read_any
            || self.f.pair_reads != pairs
            || super::catch_any::reads_member(body, !self.cx.scopes[self.module].is_std);
        // A write of a frozen value raises its `TypeError` the same way (`emit_fault`); the
        // writes it guards (a member's or an element's) don't make the `try` any less plain.
        let frozen = self.f.frozen_faults != faults;
        let fault_defs = (frozen && !called_any).then(|| self.frozen_fault_defs());
        // A conversion out of `any` that may fail raises its `TypeError` the same way (#4712).
        let faulted = frozen || self.f.cast_faults != casts;
        // So does a std method given an argument out of range, a `RangeError` (range_faults.rs).
        let ranged = self.f.range_faults != ranges;
        let typed = calls_any || faulted;
        let plain = |cx: &mut Self| {
            let left = super::plain_try::plain_try(
                &b,
                outer,
                cx.cx.ty.never,
                fault_defs.as_deref(),
                cx.f.json_calls != json_calls,
                &|l| cx.late_local(l),
                &|t| cx.rethrows_fault(t),
            );
            left.is_some_and(|b| {
                (b.moved.into_iter()).all(|(l, t)| cx.keeps_moved(l, t))
                    && b.closures.into_iter().all(|d| cx.keeps_outer(d))
            })
        };
        let calls_any = match typed || ranged {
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
                // Only an operation on an `any` or a runtime fault widens a typed `catch`
                // (#4690), not a member read that may meet a view of a nothing.
                let calls = super::range_faults::Faults {
                    calls_any,
                    widens: called_any || read_any || faulted || ranged,
                    json: self.f.json_calls != json_calls,
                    typed,
                    ranged,
                };
                Some(self.catch_clause(srcs, pat.as_ref(), blk, calls, span))
            }
            None => {
                self.pass_on(srcs);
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
    /// still gets a local when something is caught (lowering stores the error there). `calls`: the
    /// runtime faults the `try` may raise.
    fn catch_clause(
        &mut self,
        srcs: Vec<ThrowSrc>,
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        calls: super::range_faults::Faults,
        span: Span,
    ) -> (Option<LocalId>, hir::Block) {
        if !self.cx.scopes[self.module].is_std {
            self.cx.note_place(|p| p.catches.push(span));
            self.cx.fn_sites.takes_errors = true;
        }
        let read = pat.is_some_and(|p| match &p.kind {
            ast::PatternKind::Ident(n) => !only_rethrown(blk, &n.name),
            _ => true,
        });
        if self.error_rules() && read {
            // `e: unknown` is the thrown value whatever is known to throw (a runtime fault too).
            let value = pat.and_then(|p| Some((p, self.catches_value(p, blk)?)));
            let fault = self.catches_fault(&srcs, blk);
            match (self.cx.common_error(), value) {
                (Some(t), Some((p, ty))) => {
                    self.note_value_catch(p, blk);
                    let (whole, blk) = value_bound(p, ty, blk);
                    return self.handler(srcs, Some(&whole), &blk, (t, fault), span);
                }
                (Some(t), None) if !fault => {
                    return self.handler(srcs, pat, blk, (t, false), span);
                }
                _ => {}
            }
        }
        // (With one error type for all also one without a variable: what it catches isn't known.)
        let common = crate::throws::common::common();
        let common = common.catch && (read || common.types);
        let common = common
            && self.cx.common_module(self.module)
            // With one error type for all, velt_vir finds what throws (lower/can_throw/): a getter
            // read through `any`, a `toString`. What this sees in the body doesn't say.
            && (crate::throws::common::common().types
                || !self.catches_nothing(&srcs)
                    && (!crate::throws::common::common().by_value
                        || self.cx.calls_by_value(&srcs)));
        if common {
            if let Some(t) = self.cx.common_error() {
                let fault = self.catches_fault(&srcs, blk);
                return self.handler(srcs, pat, blk, (t, fault), span);
            }
        }
        let thrown = self.catch_type(srcs.clone(), span);
        let ety = self.not_fn_catch_type(thrown, calls, pat, blk, &srcs, span);
        let fault = ety != thrown;
        let ety = self.proxy_call_catch_type(ety, &srcs, calls.calls_any);
        self.handler(srcs, pat, blk, (ety, fault), span)
    }

    /// A `catch` clause's variable `pat` of type `ety` declared, and its body `blk` checked.
    /// `fault`: the type holds a `TypeError` that nothing the `try` throws has
    /// (`FnFrame::fault_catch`).
    pub(super) fn handler(
        &mut self,
        srcs: Vec<ThrowSrc>,
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        (ety, fault): (TyId, bool),
        span: Span,
    ) -> (Option<LocalId>, hir::Block) {
        // `catch ({ message }) { … }`: `catch (<caught>) { const { message } = <caught>; … }`.
        if let Some(p) = pat.filter(|p| !matches!(p.kind, ast::PatternKind::Ident(_))) {
            let name = ast::Ident {
                name: "<caught>".into(),
                span: p.span,
            };
            let mut stmts = vec![destructured(p, name.clone())];
            stmts.extend(blk.stmts.iter().cloned());
            let blk = ast::Block {
                stmts,
                span: blk.span,
            };
            let whole = ast::Pattern {
                kind: ast::PatternKind::Ident(name),
                ..p.clone()
            };
            return self.handler(srcs, Some(&whole), &blk, (ety, fault), span);
        }
        self.push_scope_until(blk.span.hi);
        let local = match pat.map(|p| (&p.kind, p.span)) {
            Some((ast::PatternKind::Ident(n), _)) => {
                let l = self.declare_local(n, ety, LocalKind::Const);
                if n.name != "<caught>" && self.is_plain_error(ety) {
                    self.f.plain_catch.push(l);
                }
                let c = crate::throws::common::common();
                let common = c.catch && c.keep && !fault && self.cx.is_common_error(ety);
                // One tested before it is thrown on is what the `try` throws but for what the tests
                // took: the tests aren't followed, so it counts as an error of no known class.
                let tested = common && self.error_rules() && tested(blk, &n.name);
                let rethrown = only_rethrown(blk, &n.name) || common && !tested;
                let std = self.cx.scopes[self.module].is_std;
                if !rethrown && !std && !untested::tested(blk, &n.name) {
                    self.f.untested.push(l);
                }
                if rethrown || !std && (!self.cx.fn_sites.user_vars || self.f.untested.contains(&l))
                {
                    self.f.caught.push((l, srcs, rethrown));
                }
                if self.cx.any_type() == Some(ety)
                    && (self.cx.any_calls_flagged() || self.cx.fn_sites.any_now.live)
                {
                    self.f.any_caught.push(l);
                }
                let user = !self.cx.scopes[self.module].is_std;
                if fault && user && self.cx.dynamic(ety).is_none() {
                    self.f.fault_catch.push(l);
                }
                Some(l)
            }
            None if ety != self.cx.ty.never => {
                let n = ast::Ident {
                    name: "<caught>".into(),
                    span,
                };
                Some(self.declare_local(&n, ety, LocalKind::Const))
            }
            _ => None,
        };
        let hb = self.block(blk);
        self.pop_scope();
        (local, hb)
    }

    /// `throw e` of a `catch` variable `e` that nothing tests (so never narrowed: its type is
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
        let untested = self.f.untested.contains(l);
        let found = (self.f.caught.iter()).find(|(c, _, only)| c == l && (*only || untested));
        let Some((_, srcs, _)) = found.cloned() else {
            return;
        };
        self.pass_on(srcs);
    }

    /// Is what the handler `blk` catches of `srcs` nothing but a fault of Velt's own checks
    /// (`FnFrame::fault_catch`)? Only a `throw` in it asks: with one error type for all, the
    /// variable's type says nothing of it. So nothing is found out for a handler without one:
    /// it takes the bodies of all that the `try` calls, checked inside this one.
    fn catches_fault(&mut self, srcs: &[ThrowSrc], blk: &ast::Block) -> bool {
        (!crate::throws::common::common().types || super::rethrow::throws(blk))
            && self.catches_nothing(srcs)
    }

    /// Do `srcs` throw nothing, as known now?
    fn catches_nothing(&mut self, srcs: &[ThrowSrc]) -> bool {
        let t = crate::throws::srcs_now(self.cx, srcs);
        let t = self.cx.assume_vars_known(t);
        t.is_none_or(|t| t == self.cx.ty.never)
    }

    /// Defer `check`, of a type this body gives something from what `check.srcs` throw as known
    /// now (a `catch` variable's, the `E` of a call's `Promise<T, E>`, a function value's). std's
    /// unit keeps those sources with the body: a program may make them throw more
    /// (`throws::std_callers`). Not where the type has the one error type for all: nothing is more.
    pub(crate) fn throw_check(&mut self, check: ThrowCheck) {
        let one = self.cx.ty.table.one_error;
        let all = one.is_some() && check.observed == one;
        let std = self.cx.units_stage == crate::units::Stage::Std && !all;
        if let Some(d) = self.body_def.filter(|_| std) {
            let mut srcs = (check.srcs.iter())
                .filter(|s| !matches!(s, ThrowSrc::Direct(..)))
                .map(|s| (s.clone(), check.observed))
                .peekable();
            if srcs.peek().is_some() {
                let typed = &mut self.cx.unit_sums.typed_throws;
                typed.entry(d).or_default().extend(srcs);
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

/// Does a condition in `blk` ask about the name `name` (`if (e instanceof Refused)`)?
fn tested(blk: &ast::Block, name: &str) -> bool {
    struct Tests<'n> {
        name: &'n str,
        found: bool,
    }
    impl Tests<'_> {
        fn ask(&mut self, cond: &ast::Expr) {
            let mut u = Named {
                name: self.name,
                found: false,
            };
            velt_syntax::visit::walk_expr(cond, &mut u);
            self.found |= u.found;
        }
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Tests<'_> {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            match &s.kind {
                ast::StmtKind::If { cond, .. } => self.ask(cond),
                ast::StmtKind::Switch { discriminant, .. } => self.ask(discriminant),
                _ => {}
            }
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Cond { cond, .. } = &e.kind {
                self.ask(cond);
            }
        }
    }
    struct Named<'n> {
        name: &'n str,
        found: bool,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Named<'_> {
        fn expr(&mut self, e: &'a ast::Expr) {
            self.found |= matches!(&e.kind, ast::ExprKind::Ident(i) if i.name == self.name);
        }
    }
    let mut t = Tests { name, found: false };
    velt_syntax::visit::walk_block(blk, &mut t);
    t.found
}

/// `catch (<caught>) { const <pattern>: <ty> = <caught>; … }`.
fn value_bound(
    p: &ast::Pattern,
    ty: ast::TypeExpr,
    blk: &ast::Block,
) -> (ast::Pattern, ast::Block) {
    let name = ast::Ident {
        name: "<caught>".into(),
        span: p.span,
    };
    let mut bound = destructured(p, name.clone());
    if let ast::StmtKind::Var(v) = &mut bound.kind {
        v.ty = Some(ty);
        v.kind = ast::VarKind::Let;
    }
    let mut stmts = vec![bound];
    stmts.extend(blk.stmts.iter().cloned());
    let whole = ast::Pattern {
        kind: ast::PatternKind::Ident(name),
        ..p.clone()
    };
    let span = blk.span;
    (whole, ast::Block { stmts, span })
}

/// `const <pattern> = <name>;`
fn destructured(pattern: &ast::Pattern, name: ast::Ident) -> ast::Stmt {
    let span = pattern.span;
    ast::Stmt {
        kind: ast::StmtKind::Var(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern: pattern.clone(),
            ty: None,
            init: Some(super::callback::synth(ast::ExprKind::Ident(name), span)),
            span,
            c_const: false,
            c_global: None,
        }),
        span,
    }
}
