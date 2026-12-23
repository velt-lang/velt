//! Statement checking: blocks, declarations (incl. destructuring), `return`, `if` (with null
//! narrowing), `throw`, `try`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::narrow::{literal_of, Fact};
use super::pattern::BindCtx;
use super::stmt_shapes::{closure_def, is_empty_array, is_super_call, void_op};
use super::{FnCx, LocalKind, Want};
use crate::defs::FnKind;
use crate::hir::{self, StmtKind as S};

impl FnCx<'_, '_> {
    pub fn block(&mut self, b: &ast::Block) -> hir::Block {
        self.block_narrowed(b, &[])
    }

    /// A block whose scope starts with the `narrow` facts assumed.
    pub fn block_narrowed(&mut self, b: &ast::Block, narrow: &[Fact]) -> hir::Block {
        self.block_narrowed_ending(b, narrow).0
    }

    /// [`block_narrowed`](Self::block_narrowed), and the facts that still hold at the end of
    /// the block: those assumed at its start that its statements did not undo, and those its
    /// own statements established (`y = "filled";`, `if (y == null) return;`).
    pub(super) fn block_narrowed_ending(
        &mut self,
        b: &ast::Block,
        narrow: &[Fact],
    ) -> (hir::Block, Vec<Fact>) {
        self.push_scope_until(b.span.hi);
        for fact in narrow {
            self.narrow(fact);
        }
        let mut stmts = vec![];
        self.stmts_into(&b.stmts, &mut stmts);
        let facts = self.scope_end_facts();
        self.pop_scope();
        stmts.shrink_to_fit();
        let block = hir::Block {
            stmts,
            value: None,
            span: b.span,
        };
        (block, facts)
    }

    pub fn stmts_into(&mut self, stmts: &[ast::Stmt], out: &mut Vec<hir::Stmt>) {
        let at = self.open_class_lets(out);
        self.stmts_in_scope(stmts, out);
        self.close_class_lets(at, out);
        // A function body's own scope is never popped: its `let x;` never assigned end here.
        // (A member of a recursive closure group has its captures' scope outside it.)
        let body_scopes = 1 + usize::from(self.f.groups.member_of.is_some());
        if self.f.scopes.len() == body_scopes {
            let left: Vec<hir::LocalId> = self.f.untyped_lets.keys().copied().collect();
            self.report_untyped_lets(left.into_iter());
        }
    }

    fn stmts_in_scope(&mut self, stmts: &[ast::Stmt], out: &mut Vec<hir::Stmt>) {
        // `const [f, g] = [() => …, () => …];`: a declaration per name (`closure_arrays`).
        let split = super::closure_arrays::split(stmts);
        let stmts: &[ast::Stmt] = &split;
        // The property writes a cast took as members (#921).
        let mut taken: Vec<usize> = vec![];
        // `const`s that closures written before them use (`forward_consts`).
        let mut early = vec![];
        let forward = super::forward_consts::find(stmts, &mut early);
        self.report_early_reads(&early);
        for (i, s) in stmts.iter().enumerate() {
            if taken.contains(&i) {
                continue;
            }
            if forward.iter().any(|f| f.first == i) {
                self.forward_declare(stmts, &forward, i, out);
            }
            if let ast::StmtKind::Var(v) = &s.kind {
                if let Some(src) = super::for_map_held::loop_only_source(v, &stmts[i + 1..]) {
                    self.f.loop_only_iters.insert(src);
                }
                self.kept_option_casts
                    .extend(super::expr::tested_init_cast(v, &stmts[i + 1..]));
                if matches!(v.kind, ast::VarKind::Using | ast::VarKind::AwaitUsing) {
                    // The rest of the block runs in a `try` whose `finally` disposes (using.rs).
                    return self.using_decl(v, s.span, &stmts[i + 1..], out);
                }
                // `const f = fn as T; f.a = …;`: the cast may take the writes (#921).
                if let Some(pending) = super::expr::callable_writes(v, &stmts[i + 1..]) {
                    let outer = self.f.callable_writes.replace(pending);
                    self.stmt(s, out);
                    let done = std::mem::replace(&mut self.f.callable_writes, outer);
                    taken.extend(done.into_iter().flat_map(|p| p.used).map(|k| i + 1 + k));
                    continue;
                }
            }
            self.stmt(s, out);
        }
    }

    pub fn push(out: &mut Vec<hir::Stmt>, kind: S, span: Span) {
        out.push(hir::Stmt { kind, span });
    }

    pub fn stmt(&mut self, s: &ast::Stmt, out: &mut Vec<hir::Stmt>) {
        let _here = velt_common::ice::at(s.span);
        // `super(args)` only where it runs exactly once on every path (`ctor::super_sites`): a
        // statement of the constructor's body itself, or one per branch of an `if` / `else`;
        // never in a loop, `try` or a branch the other path skips.
        let site = self.f.kind == FnKind::Ctor && self.f.super_sites.contains(&s.span);
        self.f.super_ok = site && !self.f.super_called && is_super_call(s);
        self.f.stmt_depth += 1;
        let (at, checks) = (out.len(), self.f.late.checks.len());
        self.stmt_noting_any(s, out);
        if self.f.late.checks.len() > checks {
            // Reads of a `const` whose initializer may still run (`late_consts`).
            let late = self.f.late.checks.split_off(checks);
            let late = self.late_check_stmts(late, s.span);
            out.splice(at..at, late);
        }
        self.f.stmt_depth -= 1;
        self.f.super_ok = false;
    }

    pub(super) fn stmt_inner(&mut self, s: &ast::Stmt, out: &mut Vec<hir::Stmt>) {
        use ast::StmtKind as A;
        let span = s.span;
        match &s.kind {
            A::Var(v) => self.var_decl(v, span, out),
            A::Expr(e) => {
                // `assertIsT(x);` (`asserts v is T`) narrows `x` after it (`predicates.rs`).
                let facts = self.assertion_facts(e);
                let h = self.expr_stmt(e);
                self.f.loose_never_call |= self.loose_never_stmt(e, &h);
                Self::push(out, S::Expr(h), span);
                if let Some(p) = facts {
                    self.assertion_checked(p, span, out);
                }
            }
            A::Return(e) => self.return_stmt(e.as_ref(), span, out),
            A::If { cond, then, els } => self.if_stmt(cond, then, els.as_deref(), span, out),
            A::While { .. } | A::DoWhile { .. } | A::For { .. } | A::ForOf { .. } => {
                self.loop_stmt(s, None, out)
            }
            A::Break(label) => {
                if let Some(i) = self.loop_target(label.as_ref(), "break", span) {
                    self.f.loops[i].has_break = true;
                    if self.f.loops[i].is_switch || self.f.loops[i].continue_states.is_some() {
                        let st = self.narrow_state_at(self.f.loops[i].depth);
                        self.f.loops[i].break_states.push(st);
                    }
                    Self::push(out, S::Break(label.as_ref().map(|l| l.name.clone())), span);
                }
            }
            A::Continue(label) => {
                if let Some(i) = self.loop_target(label.as_ref(), "continue", span) {
                    // Across a `switch` (a HIR loop of its own), `continue` needs the label.
                    let crosses_switch = i + 1 < self.f.loops.len();
                    let lp = &mut self.f.loops[i];
                    lp.has_continue = true;
                    let depth = lp.depth;
                    if lp.continue_states.is_some() {
                        let st = self.narrow_state_at(depth);
                        self.f.loops[i]
                            .continue_states
                            .iter_mut()
                            .for_each(|c| c.push(st.clone()));
                    }
                    let lp = &mut self.f.loops[i];
                    lp.needs_label |= crosses_switch;
                    let target = match label {
                        Some(l) => Some(l.name.clone()),
                        None if crosses_switch => lp.hir_label(),
                        None => None,
                    };
                    Self::push(out, S::Continue(target), span);
                }
            }
            A::Switch {
                discriminant,
                cases,
            } => self.switch_stmt(discriminant, cases, None, span, out),
            A::Block(b) => self.block_stmt(b, false, span, out),
            A::Unsafe(b) => self.block_stmt(b, true, span, out),
            A::Labeled { label, body } => match body.kind {
                A::While { .. } | A::DoWhile { .. } | A::For { .. } | A::ForOf { .. } => {
                    self.loop_stmt(body, Some(label), out)
                }
                A::Switch {
                    ref discriminant,
                    ref cases,
                } => self.switch_stmt(discriminant, cases, Some(label), body.span, out),
                _ => {
                    self.cx.err(
                        "labels are only supported on loops and `switch`",
                        label.span,
                    );
                    self.stmt(body, out);
                }
            },
            A::Throw(e) => {
                let h = self.throw_expr(e, span);
                Self::push(out, S::Expr(h), span);
            }
            A::Try {
                body,
                catch,
                finally,
            } => self.try_stmt(body, catch.as_ref(), finally.as_ref(), span, out),
            // Hoisted to its own definition by `collect::nested`.
            A::Item(_) => {}
            A::Empty => {}
        }
    }

    /// `else` branch / braceless body: a one-statement block with its own scope, and the facts
    /// that still hold where it falls through (see [`block_narrowed_ending`]).
    ///
    /// [`block_narrowed_ending`]: Self::block_narrowed_ending
    fn stmt_as_block_ending(&mut self, s: &ast::Stmt, narrow: &[Fact]) -> (hir::Block, Vec<Fact>) {
        if let ast::StmtKind::Block(b) = &s.kind {
            return self.block_narrowed_ending(b, narrow);
        }
        self.push_scope_until(s.span.hi);
        for fact in narrow {
            self.narrow(fact);
        }
        let mut stmts = vec![];
        self.stmt(s, &mut stmts);
        let facts = self.scope_end_facts();
        self.pop_scope();
        stmts.shrink_to_fit();
        let block = hir::Block {
            stmts,
            value: None,
            span: s.span,
        };
        (block, facts)
    }

    /// Expression in statement position (value discarded).
    pub fn expr_stmt(&mut self, e: &ast::Expr) -> hir::Expr {
        // `a && f();`: `if (a) f();` (`expr::logical_stmt`).
        if let Some(h) = (self.logical_stmt(e)).or_else(|| self.per_branch_statement(e)) {
            return h;
        }
        let unit = Some(self.cx.ty.unit);
        match &e.kind {
            ast::ExprKind::Update { .. } | ast::ExprKind::Assign { op: Some(_), .. }
                if self.late_let_rmw(e) =>
            {
                self.expr(e, unit, Want::Borrow)
            }
            ast::ExprKind::Update { op, prefix, target } => {
                self.update(*op, *prefix, target, false, e.span)
            }
            ast::ExprKind::Assign { op, target, value } => self.assign(*op, target, value, e.span),
            ast::ExprKind::Paren(inner)
                if matches!(
                    inner.kind,
                    ast::ExprKind::Update { .. }
                        | ast::ExprKind::Assign { .. }
                        | ast::ExprKind::Comma(_)
                ) =>
            {
                self.expr_stmt(inner)
            }
            ast::ExprKind::Comma(items) => self.dropped_comma(items, e.span),
            // `await null;`: one step (`expr::await_value`).
            ast::ExprKind::Await(inner)
                if self.f.is_async && crate::body::expr::await_value::nothing_lit(inner) =>
            {
                self.await_step(e.span)
            }
            // `void e;`: evaluates `e` and ignores its value (also a promise's).
            ast::ExprKind::Unary {
                op: ast::UnaryOp::Void,
                expr,
            } => {
                self.stmt_yields(expr);
                let h = self.discarded_expr(expr);
                self.discard_hand_back(h)
            }
            _ => {
                self.stmt_yields(e);
                let h = self.discarded_expr(e);
                self.check_floating(e, &h);
                self.discard_hand_back(h)
            }
        }
    }

    fn if_stmt(
        &mut self,
        cond: &ast::Expr,
        then: &ast::Block,
        els: Option<&ast::Stmt>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let (when_true, when_false) = self.narrowing(cond);
        let c = self.cond(cond);
        let c = self.primitive_guard(cond, c);
        let exhausted_before = self.exhausted_union_local();
        let before = self.narrow_state();
        let super_before = (self.f.super_called, self.f.before_super);
        // Each branch starts from the state before the `if` with the condition's facts assumed,
        // and ends with what still holds there: a branch's own assignments win over the facts it
        // started from (#1226). Those end states are joined below.
        // `if (Sha.isSupported())`, `if (typeIs<A, B>())`: what the `then` branch may call.
        let guards = self.enter_guards(&c);
        let unmarked = self.instanceof_unmark(cond);
        // A branch a condition constant while compiling never takes (`dead_code.rs`).
        let known = crate::body::dead_code::const_bool(cond);
        let (t, then_facts) = self.dead_if(known == Some(false), |s| {
            s.block_narrowed_ending(then, &when_true)
        });
        self.restore_marks(unmarked);
        self.exit_guards(guards);
        then_facts.iter().for_each(|f| self.narrow(f));
        let after_then = self.narrow_state();
        self.restore_narrowing(&before);
        // Each branch starts from the state before the `if`: `super(...)` once in each.
        let super_then = (self.f.super_called, self.f.before_super);
        (self.f.super_called, self.f.before_super) = super_before;
        let (e, els_facts) = match els {
            Some(s) => {
                let (b, facts) = self.dead_if(known == Some(true), |this| {
                    this.stmt_as_block_ending(s, &when_false)
                });
                (Some(b), facts)
            }
            // No `else`: the false facts hold where the `if` is skipped.
            None => (None, when_false),
        };
        els_facts.iter().for_each(|f| self.narrow(f));
        self.f.super_called |= super_then.0;
        self.f.before_super &= super_then.1;
        let then_div = crate::flow::block_diverges(&t, &self.cx.ty);
        let els_div = e
            .as_ref()
            .is_some_and(|b| crate::flow::block_diverges(b, &self.cx.ty));
        // Only the branches that fall through decide what still holds after the `if`
        // (`if (x == null) return;` narrows `x` for the rest of the block).
        match (then_div, els_div) {
            (false, false) => self.meet_narrowing(&after_then),
            (false, true) => self.restore_narrowing(&after_then),
            _ => {}
        }
        Self::push(
            out,
            S::If {
                cond: c,
                then: t,
                els: e,
            },
            span,
        );
        if !exhausted_before && self.exhausted_union_local() {
            // Every member of a union local was handled by a branch that left: the rest of
            // the block is unreachable (an `instanceof` / `typeof` chain is exhaustive).
            let msg = self.str_lit("unreachable: every union member was handled", span);
            let never = self.cx.ty.never;
            let p = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
            Self::push(out, S::Expr(p), span);
        }
    }

    pub(super) fn var_decl(&mut self, v: &ast::VarDecl, span: Span, out: &mut Vec<hir::Stmt>) {
        if v.kind == ast::VarKind::Const && v.init.is_none() {
            self.cx
                .err("`const` declarations must be initialized", v.span);
        }
        // `weak T | null` may type a `let` or `const` naming one variable.
        let var = matches!(v.kind, ast::VarKind::Let | ast::VarKind::Const)
            && matches!(v.pattern.kind, ast::PatternKind::Ident(_));
        let ann = v.ty.as_ref().map(|t| self.resolve_as(t, var));
        let weak = ann.is_some_and(|(_, weak)| weak);
        let ann = ann.map(|(t, _)| t);
        if let (ast::PatternKind::Ident(name), Some(ty), true) = (&v.pattern.kind, ann, weak) {
            return self.weak_var_decl(v, name, ty, span, out);
        }
        if let ast::PatternKind::Ident(name) = &v.pattern.kind {
            let init_ty = v.init.as_ref().and_then(crate::throws::written_init_type);
            if let Some(t) = v.ty.as_ref().or(init_ty) {
                self.cx.note_written_type(name.span, t.span);
            }
            self.f.literal_binding = v.init.as_ref().map(|e| (name.name.clone(), e.span));
            self.decl_keeping_arms(v, name, ann, span, out);
            if v.init.is_none() {
                if let Some(l) = self.declared_local(&name.name) {
                    self.f.unset_lets.insert(l);
                }
            }
            self.note_std_const(v, name, out);
            // `const f = () => …`: a function with no `this` of its own (`literal_this.rs`).
            if v.kind == ast::VarKind::Const && v.init.as_ref().is_some_and(super::expr::is_arrow) {
                if let Some(l) = self.declared_local(&name.name) {
                    self.f.arrow_consts.insert(l);
                }
            }
            return self.note_named_fn(v, name);
        }
        let Some(e) = &v.init else {
            self.cx.err(
                "destructuring declarations must be initialized",
                v.pattern.span,
            );
            return;
        };
        // `const { a } = K!`: a part of a module constant evaluated at each use, taken over.
        let root = self.per_use_init_root(e);
        self.pattern_decl(v, e, ann, span, out);
        self.note_this_array_pattern(v);
        self.per_use_destructured(root, &v.pattern);
    }

    /// `const <pattern> = e` (`v`, `ann`: its annotation).
    fn pattern_decl(
        &mut self,
        v: &ast::VarDecl,
        e: &ast::Expr,
        ann: Option<hir::TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.names_past_literal(v);
        if self.literal_pattern_decl(v, out) || self.computed_key_decl(v, out) {
            return;
        }
        if super::pattern_defaults::has_default(&v.pattern)
            || super::object_rest::has_object_rest(&v.pattern)
            || super::index_keys::has_index_key(&v.pattern)
            || self.tuple_with_rest(v, e, ann)
        {
            let e = match &v.ty {
                // `const { a = 1 }: Opts = x`: the annotation types the value taken apart.
                Some(t) => self.typed_temp(e, t, out),
                None => e.clone(),
            };
            return self.decl_with_defaults(v.kind, &v.pattern, e, out);
        }
        let init = match ann {
            Some(t) => self.expr_coerce(e, t, Want::Borrow),
            // What is taken apart is the payload of a narrowed value (`checked_copies`).
            None => self.pattern_init(e, &v.pattern),
        };
        // `const [x, ...ts] = t` of a `readonly [X, ...T[]]`: by position (`array_rest.rs`).
        let array_rest = self.cx.ty.array_rest_of(init.ty).is_some();
        // `const [a, b] = v` of an `any`: read through it (`literal_patterns`).
        if (self.cx.dynamic(init.ty).is_some() || array_rest)
            && matches!(
                v.pattern.kind,
                ast::PatternKind::Array { .. } | ast::PatternKind::Object { .. }
            )
        {
            let name = ast::Ident {
                name: format!("#d{}", self.f.locals.len()),
                span,
            };
            self.hidden_local(name.clone(), init, false, out);
            let tmp = super::pattern_defaults::mk(ast::ExprKind::Ident(name), span);
            if array_rest {
                return self.decl_with_defaults(v.kind, &v.pattern, tmp, out);
            }
            return self.any_pattern_decls(v.kind, &v.pattern, &tmp, out);
        }
        if let ast::PatternKind::Object { fields, rest: None } = &v.pattern.kind {
            if self.reads_properties(init.ty, fields) {
                if let Some(src) = self.method_source(fields, e, init.clone(), out) {
                    return self.object_decls(v.kind, fields, None, &src, out);
                }
                return self.property_decls(v.kind, fields, init, out);
            }
        }
        // `const [a, b] = gen()`: the values the pattern needs, as an array.
        let init = self.destructured(&v.pattern, init);
        let place = super::places::is_place(&init);
        let ctx = BindCtx::Let {
            mutable: v.kind == ast::VarKind::Let,
            place,
        };
        // `const [[a, b]] = [gen()]`: the inner pattern takes its iterable apart afterwards.
        let split = self.split_nested(&v.pattern, init.ty);
        let pattern = split.as_ref().map_or(&v.pattern, |(p, _)| p);
        let pat = self.pattern(pattern, init.ty, ctx);
        let numbers = self.std_number_bindings(&pat, &init, false);
        Self::push(out, S::LetPat { pat, init }, span);
        out.extend(numbers);
        if let Some((_, nested)) = split {
            self.nested_decls(v.kind, nested, out);
        }
    }

    /// An initializer of a variable without a type whose type cannot be inferred (`[]`):
    /// reported. Shared by `let x = v` and the first assignment of `let x;` (`untyped_let`).
    pub(super) fn reject_untyped_init(&mut self, e: &ast::Expr) -> bool {
        if !is_empty_array(e) {
            return false;
        }
        self.cx.error(
            Diagnostic::error("cannot infer the element type of `[]`", e.span)
                .with_note("annotate the variable, e.g. `const xs: i64[] = []`"),
        );
        true
    }

    pub(crate) fn simple_decl(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<hir::TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let constant = ann.is_none() && v.kind == ast::VarKind::Const;
        if (constant && self.group_member_decl(v, name, span, out))
            || self.cast_null_let(v, name, ann, span, out)
        {
            return;
        }
        // Declared from a literal and used as one integer type: that type (`literal_locals`).
        let decided = ann
            .is_none()
            .then(|| self.literal_decided(name.span))
            .flatten();
        let ann = ann.or(decided);
        if let Some(e) = v.init.as_ref().filter(|_| ann.is_none()) {
            self.reject_untyped_init(e);
        }
        if self.late_const_decl(v, name, ann, span, out) {
            return;
        }
        // `const r = Object.assign(place, ...)`: the call, then `const r = place`.
        if let Some(place) = (v.init.as_ref()).and_then(|e| self.assign_decl_split(e, out)) {
            let v = ast::VarDecl {
                init: Some(place),
                ..v.clone()
            };
            return self.simple_decl(&v, name, ann, span, out);
        }
        let alias = self.note_using_alias(v); // `const s = m as Sub` of a `using` `m`
        let init = match self.borrowed_const(v, name, ann, span, out) {
            Ok(()) => return,
            Err(Some(h)) => Some(h),
            Err(None) => v.init.as_ref().map(|e| match ann {
                // `const t: readonly string[] = NAMES`: a read-only variable may hold a copy.
                Some(t) if v.ty.as_ref().is_some_and(crate::body::is_readonly_array) => {
                    let h = self.expr(e, Some(t), Want::Move);
                    self.readonly_array_arg(h, t)
                }
                Some(t) => {
                    // Stored into the variable's site (`throws::fn_flows`).
                    let site =
                        (v.ty.as_ref()).and_then(|w| self.cx.site_in(w.span, t).or(Some(w.span)));
                    self.stored_into(site, |s| s.expr_coerce(e, t, Want::Move))
                }
                None => self.untyped_init(v, e, name),
            }),
        };
        // `let x: T;` that a closure assigns: a `T | undefined` underneath (`late_let_read`).
        let late = self.late_let(v, name, ann, init.is_none());
        let ann = match (late, ann) {
            (true, Some(t)) => Some(self.cx.ty.option_of(t, hir::Nothing::Undefined)),
            _ => ann,
        };
        // `let x: T | undefined;` starts as `undefined`, as in JavaScript (issue #930).
        let init = match (init, ann) {
            (None, Some(t))
                if v.kind == ast::VarKind::Let
                    && self.cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined()) =>
            {
                Some(self.nothing_value(hir::Nothing::Undefined, t, name.span))
            }
            // `let x: any;` and `let x: unknown;` start as `undefined` too.
            (None, Some(t))
                if v.kind == ast::VarKind::Let
                    && matches!(
                        self.cx.dynamic(t),
                        Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
                    ) =>
            {
                self.cx.dynamic_undefined(t, name.span)
            }
            (init, _) => init,
        };
        let ty = match (ann, &init) {
            (Some(t), _) => t,
            (None, Some(h)) => h.ty,
            // Typed by its first assignment (`untyped_let`).
            (None, None) if v.kind == ast::VarKind::Let => self.cx.ty.error,
            (None, None) => {
                self.cx.err(
                    format!("type annotations needed for `{}`", name.name),
                    name.span,
                );
                self.cx.ty.error
            }
        };
        // `let f = () => {}`: assigning a throwing closure makes `f` throw (`throws::fn_types`).
        let (ty, init) = match init {
            Some(h) if ann.is_none() && v.kind == ast::VarKind::Let => {
                let site = self.cx.untyped_let_site(ty, name.span, self.module);
                let at = self.cx.site_in(name.span, site);
                self.flow_into(&h, at);
                let outer = self.set_target(at);
                let h = if site == ty { h } else { self.coerce(h, site) };
                self.set_target(outer);
                (site, Some(h))
            }
            init => (ty, init),
        };
        // `const r = log("x")`: `undefined`, as in TypeScript (void_local.rs).
        let (ty, init) = match init {
            Some(h) if ty == self.cx.ty.unit && ann.is_none() => {
                let h = self.void_as_undefined(h);
                (h.ty, Some(h))
            }
            init => (ty, init),
        };
        if ty == self.cx.ty.unit {
            self.cx.error(Diagnostic::error(
                format!("variable `{}` cannot have type `void`", name.name),
                name.span,
            ));
        }
        let kind = match v.kind {
            ast::VarKind::Const | ast::VarKind::Let if alias.is_some() => LocalKind::Using,
            ast::VarKind::Const => LocalKind::Const,
            ast::VarKind::Let => LocalKind::Let,
            ast::VarKind::Using | ast::VarKind::AwaitUsing => LocalKind::Using,
        };
        // Declared after the initializer is checked: `let x = x + 1` sees the outer `x`.
        if kind == LocalKind::Const {
            if let Some(h) = &init {
                self.rec_closure_decl(name.span, h);
            }
        }
        let local = self.declare_local(name, ty, kind);
        if late {
            self.f.late_lets.insert(local);
        }
        self.note_trusted_local(local, ann, init.as_ref());
        self.note_this_alias((local, name.span), kind, v.ty.as_ref(), init.as_ref());
        self.note_marks(local, v.ty.as_ref(), v.init.as_ref());
        if let (None, Some(e), Some(h)) = (&v.ty, &v.init, &init) {
            self.note_readonly_init(local, e, h);
        }
        self.note_as_const_array(local, v.init.as_ref());
        if let (LocalKind::Const, Some(e), Some(h)) = (kind, &v.init, &init) {
            self.note_held_iter(local, e, h);
        }
        if v.kind == ast::VarKind::AwaitUsing {
            self.f.await_using.insert(local);
        }
        if ann.is_none() && init.is_none() && v.kind == ast::VarKind::Let {
            self.f.untyped_lets.insert(local, name.span);
        }
        if let (LocalKind::Const, None, Some(l)) = (kind, ann, v.init.as_ref().and_then(literal_of))
        {
            self.f.const_lits.insert(local, l);
        }
        if let (LocalKind::Const, Some(h)) = (kind, &init) {
            if matches!(h.kind, hir::ExprKind::AdtLit { .. }) && self.cx.in_generated_file(span) {
                self.f.built_locals.insert(local);
            }
        }
        if let (LocalKind::Const, Some(e), Some(h)) = (kind, &v.init, &init) {
            if let Some(shape) = self.regex_const_shape(e, h.ty) {
                self.f.regex_consts.insert(local, shape);
            }
            if let Some(t) = self.new_const_class(e, h.ty) {
                self.f.new_consts.insert(local, t);
            }
        }
        if let (None, Some(h)) = (ann, &init) {
            self.literal_decl(local, &name.name, h);
        }
        // A closure, or a method value (`const f = o.greet`, a block ending in its closure).
        if let (LocalKind::Const, Some(d)) = (kind, init.as_ref().and_then(closure_def)) {
            self.note_closure_const(local, d, v.init.as_ref());
        }
        if let (LocalKind::Const, Some(h)) = (kind, &init) {
            self.note_fn_value(local, h);
        }
        let root = v.init.as_ref().and_then(super::expr::read_root);
        if let (LocalKind::Const, Some(o)) = (kind, root.filter(|o| o.name != name.name)) {
            if self.is_local_name(&o.name) {
                if let Some(r) = self.lookup_local(&o.name, o.span) {
                    self.note_member_read(local, r, v.init.as_ref());
                }
            }
        }
        if let (Some(e), Some(_)) = (&v.init, init.as_ref().and_then(closure_def)) {
            if super::expr::is_member_read(e) {
                self.f.method_values.insert(local);
            }
        }
        if v.kind == ast::VarKind::Using {
            self.check_disposable(ty, false, v.span);
        }
        // `let u: string | number = "x"` holds a `string` until it is assigned (TS).
        let cast = (v.init.as_ref().and_then(super::assign_narrow::cast_type))
            .filter(|_| !init.as_ref().is_some_and(|h| self.never_comes(h)));
        match (ann, &init, cast) {
            (Some(_), Some(h), None) => self.narrow_to_assigned(local, ty, h),
            (Some(_), Some(h), Some(cast)) => self.narrow_to_cast(local, ty, cast, h),
            _ => {}
        }
        self.note_checked_copy(local, v.ty.is_none(), v.init.as_ref());
        let init = init.map(|h| self.held_in_cases(local, h, out));
        Self::push(out, S::Let { local, init }, span);
    }

    fn return_stmt(&mut self, e: Option<&ast::Expr>, span: Span, out: &mut Vec<hir::Stmt>) {
        if self.f.before_super {
            self.cx.error(
                Diagnostic::error(
                    "a constructor cannot `return` before it calls `super(...)`",
                    span,
                )
                .with_note("a derived class's constructor calls `super(...)` on every path"),
            );
        }
        if let (Some(e), Some(_)) = (e, self.f.yield_ty) {
            self.cx.error(
                Diagnostic::error("a generator cannot return a value", e.span).with_note(
                    "TypeScript allows this (the value becomes the `value` of the result with `done: true`); Velt doesn't because a finished `IteratorResult` carries no value; write `yield value;` before `return;` to produce a last value",
                ),
            );
            self.expr(e, None, Want::Move);
            Self::push(out, S::Return(None), span);
            return;
        }
        let Some(ret) = self.f.ret else {
            let h = self.infer_return(e, span);
            Self::push(out, S::Return(h), span);
            return;
        };
        match e {
            // `return;` in a function whose result may be `undefined` returns it (issue #930).
            None if self
                .cx
                .ty
                .nothing_of(ret)
                .is_some_and(|n| n.has_undefined()) =>
            {
                let value = self.mk(hir::ExprKind::Lit(hir::Lit::Null), ret, span);
                Self::push(out, S::Return(Some(value)), span);
            }
            // `return;` in a `never` function is an error too, as in TypeScript (TS2322): its
            // callers take it as never returning.
            None => {
                if ret != self.cx.ty.unit && ret != self.cx.ty.error {
                    let rn = self.cx.display(ret);
                    self.cx.error(
                        Diagnostic::error("mismatched types", span)
                            .with_note(format!("expected {rn}, found void")),
                    );
                }
                Self::push(out, S::Return(None), span);
            }
            // `return undefined;` in a `void` function is `return;`, as in TypeScript.
            Some(e)
                if ret == self.cx.ty.unit
                    && crate::body::narrow::nothing_word(e) == Some("undefined") =>
            {
                Self::push(out, S::Return(None), span);
            }
            // `return void e;` (also an arrow body `(): void => void e`) in a `void` function
            // is `e;` then `return;`, as in TypeScript.
            Some(e) if ret == self.cx.ty.unit && void_op(e).is_some() => {
                let h = self.expr_stmt(void_op(e).unwrap_or(e));
                Self::push(out, S::Expr(h), span);
                Self::push(out, S::Return(None), span);
            }
            // `return value;` in an arrow whose `void` result comes from its expected type.
            Some(e) if self.f.discards_value => {
                let h = self.expr_stmt(e);
                self.note_dropped(h.ty);
                Self::push(out, S::Expr(h), span);
                Self::push(out, S::Return(None), span);
            }
            // A TypeScript-form overload signature returning its implementation's result.
            Some(e) if self.signature_body().is_some() => {
                let h = self.signature_result(e, ret);
                Self::push(out, S::Return(Some(h)), span);
            }
            Some(e) => {
                let h = self.returned_checked(e, ret);
                if std::mem::take(&mut self.f.adopt_stmt) {
                    // A promise to adopt: stored, then the scopes are left (`async_returned`).
                    Self::push(out, S::Expr(h), span);
                    return;
                }
                self.check_this_return(&h, ret, e.span);
                Self::push(out, S::Return(Some(h)), span);
            }
        }
    }
}
