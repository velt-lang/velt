//! Loops: `while` (with null narrowing), `do...while`, C-style `for` (desugared) and
//! `for...of` over arrays (elements borrowed, or copied when Copy; a temporary array of
//! non-Copy elements is consumed instead: `ForOf { consume: true }` with owned bindings).
//! `for...of` over an iterable (`[Symbol.iterator]()`) is desugared in `for_iter.rs`, and
//! `for await` in `for_await.rs`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::for_iter::ForOfParts;
use super::loop_facts::{Checked, Entry, Kept};
use super::pattern::BindCtx;
use super::places::{frozen_source, source_root};
use super::{FnCx, LoopCx};
use crate::hir::{self, ExprKind as H, StmtKind as S, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    pub(super) fn true_lit(&self, span: Span) -> hir::Expr {
        self.mk(H::Lit(hir::Lit::Bool(true)), self.cx.ty.bool_, span)
    }

    /// Push a loop (or, with `is_switch`, a `switch`) entry for `break`/`continue`.
    pub(super) fn enter_loop(&mut self, label: Option<&ast::Ident>, is_switch: bool) {
        if let Some(l) = label {
            if self
                .f
                .loops
                .iter()
                .any(|lp| lp.label.as_deref() == Some(l.name.as_str()))
            {
                self.cx
                    .err(format!("label `{}` is already in use", l.name), l.span);
            }
        }
        self.f.loop_count += 1;
        let kind = if is_switch { "switch" } else { "loop" };
        self.f.loops.push(LoopCx {
            label: label.map(|l| l.name.clone()),
            has_continue: false,
            is_switch,
            has_break: false,
            needs_label: false,
            synth_label: format!("<{kind}#{}>", self.f.loop_count),
            depth: self.f.scopes.len(),
            break_states: vec![],
            continue_states: (!is_switch && std::mem::take(&mut self.asks_exits)).then(Vec::new),
            turns: self.f.next_turns.take(),
        });
    }

    /// Pop the innermost loop entry; returns it (its HIR label: `LoopCx::hir_label`).
    pub(super) fn exit_loop(&mut self) -> LoopCx {
        let entry = self.f.loops.pop().expect("ICE: loop stack");
        if let (Some(rounds), false) = (&entry.continue_states, entry.is_switch) {
            self.loop_exits = Some(super::loop_facts::LoopExits {
                rounds: rounds.clone(),
                breaks: entry.break_states.clone(),
            });
        }
        entry
    }

    /// `if (!c) break;`
    fn break_unless(&self, c: hir::Expr) -> hir::Stmt {
        let span = c.span;
        let not_c = self.mk(
            H::Unary {
                op: hir::UnOp::Not,
                expr: Box::new(c),
            },
            self.cx.ty.bool_,
            span,
        );
        let brk = hir::Block {
            stmts: vec![hir::Stmt {
                kind: S::Break(None),
                span,
            }],
            value: None,
            span,
        };
        hir::Stmt {
            kind: S::If {
                cond: Box::new(not_c),
                then: brk,
                els: None,
            },
            span,
        }
    }

    pub fn loop_stmt(
        &mut self,
        s: &ast::Stmt,
        label: Option<&ast::Ident>,
        out: &mut Vec<hir::Stmt>,
    ) {
        if self.loop_by_case(s, label, out) {
            return;
        }
        if self.loop_over_held(s, label, out) {
            return;
        }
        let span = s.span;
        match &s.kind {
            ast::StmtKind::While { cond, body } => {
                let p = self.for_parts(super::for_start::ForLoop {
                    cond: Some(cond),
                    update: None,
                    body,
                    label,
                    span,
                    stmt: s,
                });
                let w = S::While {
                    label: p.label,
                    cond: Box::new(p.cond),
                    body: Box::new(p.body),
                    step: None,
                };
                Self::push(out, w, span);
                // Without a `break`, the loop ends only where its condition is false
                // (`while (y === null) { y = next(); }` narrows `y` after it, #1227).
                p.when_false.iter().for_each(|f| self.narrow(f));
            }
            ast::StmtKind::DoWhile { body, cond } => {
                let entry = self.loop_entry(s, body.stmts.iter(), std::iter::once(&**cond));
                let stmts = self.keeping_known(entry, span, &mut |s, entry, _| {
                    s.do_while(body, cond, label, span, entry)
                });
                out.extend(stmts);
            }
            ast::StmtKind::For {
                init,
                cond,
                update,
                body,
            } => self.for_loop(
                init.as_deref(),
                cond.as_deref(),
                update.as_deref(),
                body,
                label,
                s,
                out,
            ),
            ast::StmtKind::ForOf {
                kind,
                pattern,
                iter,
                body,
                is_await,
            } if super::pattern_defaults::has_default(pattern)
                || super::object_rest::has_object_rest(pattern)
                || super::index_keys::has_index_key(pattern) =>
            {
                // `for (const { a = 1, ...rest } of xs)`, `for (const { 0: k, 1: v } of
                // pairs)`: each element bound to a hidden
                // variable, then taken apart as a declaration does it.
                let lp = item_loop(*kind, pattern, iter, body, *is_await, span);
                self.loop_stmt(&lp, label, out);
            }
            ast::StmtKind::ForOf {
                kind,
                pattern,
                iter,
                body,
                is_await,
            } => {
                let entry = self.loop_entry(s, body.stmts.iter(), std::iter::empty());
                let known = self.narrow_state();
                entry
                    .assigned
                    .iter()
                    .for_each(|&l| self.unnarrow_assigned(l));
                // `for (const v of m.values().map(f))`: fused into a loop over the iterator.
                if !*is_await
                    && self.fused_helper_loop(*kind, pattern, iter, body, label, span, out)
                {
                    return;
                }
                if !*is_await
                    && (self.for_in_nullable(*kind, pattern, iter, body, label, span, out)
                        || self.for_in_proxy(*kind, pattern, iter, body, label, span, out)
                        || self.for_in_record(*kind, pattern, iter, body, label, span, out))
                {
                    return;
                }
                let class_keys = match is_await {
                    true => None,
                    false => self.for_in_class_keys(iter),
                };
                let tested = match is_await {
                    true => None,
                    false => self.for_in_presence_test(pattern, iter, body),
                };
                let iter = class_keys.as_ref().unwrap_or(iter);
                let body = tested.as_ref().unwrap_or(body);
                let parts = ForOfParts {
                    kind: *kind,
                    pattern,
                    body,
                    label,
                    iter_span: iter.span,
                    span,
                    await_each: *is_await,
                };
                if entry.known.is_empty() {
                    return self.for_of_loop(iter, parts, out);
                }
                self.restore_narrowing(&known);
                let stmts = self.keeping_known(entry, span, &mut |s, entry, keep| {
                    s.for_of_known(iter, parts, entry, keep)
                });
                out.extend(stmts);
            }
            _ => unreachable!("ICE: loop_stmt on non-loop"),
        }
    }

    /// `for (kind pattern of iter) body`, or `for await`, over a source with a loop of its own.
    fn for_of_loop(&mut self, iter: &ast::Expr, p: ForOfParts<'_>, out: &mut Vec<hir::Stmt>) {
        if p.await_each {
            return self.for_await(iter, p, out);
        }
        if self.for_of_union(iter, p, out) {
            return;
        }
        let it = self.for_of_source(iter);
        // (What a `shared` holds is read where it is, never held in a variable: through the view.)
        let by_index = self.reads_array_union(&it) && !frozen_source(self.cx, &it);
        let it = match by_index {
            true => it,
            false => self.array_union_read(it, crate::body::Want::Borrow, iter.span),
        };
        let (frozen, first) = (frozen_source(self.cx, &it), self.f.locals.len());
        let root = source_root(self.cx, &it);
        self.note_loop_misses(p.pattern.span, iter);
        if by_index {
            self.for_of_array_union(it, p, out);
        } else if !self.for_of_map(iter, &it, p, out) && !self.for_of_entries(iter, &it, p, out) {
            self.for_of(it, p, out)
        }
        if frozen {
            self.frozen_elements(p.pattern.span, first);
        }
        if let Some(root) = root {
            self.loop_elements(p.pattern.span, first, root);
        }
    }

    /// [`Self::for_of_loop`] of a loop that assigns variables something is known of. The end of
    /// the body is a `continue`, so what is known there is recorded with the others; without
    /// `keep`, nothing is asked.
    fn for_of_known(
        &mut self,
        iter: &ast::Expr,
        p: ForOfParts<'_>,
        entry: &Entry,
        keep: bool,
    ) -> Checked<Vec<hir::Stmt>> {
        let mut out = vec![];
        if !keep {
            self.for_of_loop(iter, p, &mut out);
            return Checked {
                value: out,
                kept: Kept::default(),
                exits: vec![],
            };
        }
        let mut body = p.body.clone();
        let end = Span::new(p.span.file, p.span.hi, p.span.hi);
        body.stmts.push(ast::Stmt {
            kind: ast::StmtKind::Continue(None),
            span: end,
        });
        self.asks_exits = true;
        self.loop_exits = None;
        self.for_of_loop(iter, ForOfParts { body: &body, ..p }, &mut out);
        self.asks_exits = false;
        let depth = self.f.scopes.len();
        let exits = self.loop_exits.take().map(|x| x.folded(depth));
        let after = self.narrow_state();
        let mut kept = Kept::default();
        if exits.is_none() {
            kept.lost.clone_from(&entry.known);
        }
        for st in exits.iter().flat_map(|x| &x.rounds) {
            self.restore_narrowing(st);
            kept = kept.and(self.still_known(entry));
        }
        self.restore_narrowing(&after);
        // The loop ends where the next element is asked for, as known as its start.
        let mut ways = exits.map(|x| x.breaks).unwrap_or_default();
        ways.push(entry.state.clone());
        Checked {
            value: out,
            kept,
            exits: ways,
        }
    }

    fn do_while(
        &mut self,
        body: &ast::Block,
        cond: &ast::Expr,
        label: Option<&ast::Ident>,
        span: Span,
        entry: &Entry,
    ) -> Checked<Vec<hir::Stmt>> {
        let mut stmts = vec![];
        self.asks_exits = true;
        self.enter_loop(label, false);
        let (b, ended) = self.block_narrowed_ending(body, &[]);
        let mut lp = self.exit_loop();
        let label = lp.hir_label();
        let after = self.narrow_state();
        let falls = !crate::flow::block_diverges(&b, &self.cx.ty);
        let rounds = lp.continue_states.take().unwrap_or_default();
        let round = self.round_state(rounds, falls.then_some(&ended));
        // The condition is checked with what is known at the end of the body and at each
        // `continue`; it is not run when there is no way there.
        let depth = self.f.scopes.len();
        self.push_scope();
        if let Some(st) = &round {
            self.restore_narrowing(st);
        }
        let (when_true, when_false) = self.narrowing(cond);
        let c = self.cond(cond);
        let tested = self.narrow_state();
        let mut exits = lp.break_states;
        let always = matches!(cond.kind, ast::ExprKind::Lit(ast::Lit::Bool(true)));
        if round.is_some() && !always {
            when_false.iter().for_each(|f| self.narrow(f));
            exits.push(self.narrow_state_at(depth));
            self.restore_narrowing(&tested);
        }
        when_true.iter().for_each(|f| self.narrow(f));
        let kept = match &round {
            Some(_) => self.still_known(entry),
            None => Kept::default(),
        };
        self.pop_scope();
        self.restore_narrowing(&after);
        let checked = |value| Checked { value, kept, exits };
        let cspan = c.span;
        let t = self.true_lit(span);
        if matches!(cond.kind, ast::ExprKind::Lit(ast::Lit::Bool(true))) {
            // `do … while (true)` loops like `while (true)`: no test that can leave it, so
            // `flow::block_diverges` sees it never ends without a `break`, as TypeScript does
            // (for the literal only: `while ((true))` can end there).
            let w = S::While {
                label,
                cond: Box::new(t),
                body: Box::new(b),
                step: None,
            };
            Self::push(&mut stmts, w, span);
            return checked(stmts);
        }
        let brk = self.break_unless(c);
        if lp.has_continue {
            // `continue` must still evaluate the condition: put the check into `step`.
            let step_block = hir::Block {
                stmts: vec![brk],
                value: None,
                span: cspan,
            };
            let step = self.mk(H::Block(step_block), self.cx.ty.unit, cspan);
            let w = S::While {
                label,
                cond: Box::new(t),
                body: Box::new(b),
                step: Some(Box::new(step)),
            };
            Self::push(&mut stmts, w, span);
        } else {
            let bspan = b.span;
            let body = hir::Block {
                stmts: vec![
                    hir::Stmt {
                        kind: S::Block(b),
                        span: bspan,
                    },
                    brk,
                ],
                value: None,
                span: bspan,
            };
            let w = S::While {
                label,
                cond: Box::new(t),
                body: Box::new(body),
                step: None,
            };
            Self::push(&mut stmts, w, span);
        }
        checked(stmts)
    }

    #[allow(clippy::too_many_arguments)] // one parameter per part of the `for (...)` header
    pub(super) fn for_loop(
        &mut self,
        init: Option<&ast::Stmt>,
        cond: Option<&ast::Expr>,
        update: Option<&ast::Expr>,
        body: &ast::Block,
        label: Option<&ast::Ident>,
        stmt: &ast::Stmt,
        out: &mut Vec<hir::Stmt>,
    ) {
        let span = stmt.span;
        self.push_scope_until(span.hi);
        let mut stmts = vec![];
        if let Some(i) = init {
            self.stmt(i, &mut stmts);
        }
        let p = self.for_parts(super::for_start::ForLoop {
            cond,
            update,
            body,
            label,
            span,
            stmt,
        });
        // What holds of outer variables where the loop ends holds after it.
        let ended = self.scope_end_facts();
        self.pop_scope();
        ended.iter().for_each(|f| self.narrow(f));
        let w = hir::Stmt {
            kind: S::While {
                label: p.label,
                cond: Box::new(p.cond),
                body: Box::new(p.body),
                step: p.step.map(Box::new),
            },
            span,
        };
        if stmts.is_empty() {
            out.push(w);
        } else {
            stmts.push(w);
            let blk = hir::Block {
                stmts,
                value: None,
                span,
            };
            Self::push(out, S::Block(blk), span);
        }
    }

    /// Record the locals from `first` on that the `for…of` pattern at `pattern` declares (also
    /// in a map's cursor loop and the iterator protocol's): elements of a value read out of a
    /// `shared`.
    /// Record the locals from `first` on that the `for…of` pattern at `pattern` declares as
    /// elements of local `root`'s value (`Ctx::loop_roots`).
    fn loop_elements(&mut self, pattern: Span, first: usize, root: hir::LocalId) {
        let elems = self.f.locals[first..].iter().map(|l| l.span);
        let elems = elems.filter(|s| pattern.lo <= s.lo && s.hi <= pattern.hi);
        self.cx
            .note_place(|p| p.loop_roots.extend(elems.map(|s| (s, root))));
    }

    fn frozen_elements(&mut self, pattern: Span, first: usize) {
        let elems = self.f.locals[first..].iter().map(|l| l.span);
        let elems = elems.filter(|s| pattern.lo <= s.lo && s.hi <= pattern.hi);
        self.cx.note_place(|p| p.frozen_elems.extend(elems));
    }

    /// The checked source of a `for...of` or `for await`: a record is an error (it is not
    /// iterable in JS either; the message names `Object.keys`/`Object.entries`).
    pub(super) fn for_of_source(&mut self, iter: &ast::Expr) -> hir::Expr {
        // Not an in-place use of an adapted array (`iface_field`): Node also visits an element
        // the body adds to the original.
        // A branded value iterates as its primitive or class instance (`crate::brands`).
        let it = self.receiver_expr(iter);
        let it = self.record_present_iter(it, iter, "");
        let it = self.unbrand(it);
        let it = self.widen_str_literals(it);
        // `for (const x of s)` over a `shared<T>`: the value inside (#36), whatever it iterates
        // (an array, a string, a `Map`, a `Set`, a typed array).
        let it = match *self.cx.ty.kind(it.ty) {
            TyKind::Shared(_) => self.frozen_view(it, None),
            _ => it,
        };
        if self.record_args(it.ty).is_none() {
            return it;
        }
        self.record_not_iterable(it.ty, iter);
        self.error_expr(iter.span)
    }

    /// `for (kind pattern of it) body` over the checked source `it`: an iterable
    /// (`for_iter.rs`), else an array (a `Map` or `entries()` class through `entries()`).
    pub(super) fn for_of(&mut self, it: hir::Expr, p: ForOfParts<'_>, out: &mut Vec<hir::Stmt>) {
        if !p.await_each && self.cx.dynamic(it.ty) == Some(crate::any::Dynamic::Any) {
            return self.for_of_any(it, p, out);
        }
        if self.tuple_elem(it.ty, p.iter_span).is_some() {
            return self.for_of_tuple(it, p, out);
        }
        let mut it = self.array_bound_value(it, false).unwrap_or_else(|it| it);
        if self.is_iterable(it.ty) {
            return self.for_of_iterable(it, p, out);
        }
        if self.cx.class_of(it.ty).is_some() && self.method_exists(it.ty, "entries") {
            it = self.entries_of(it, p.iter_span);
            // A `Map`'s `entries()` is an iterator (a `MapIterator`), another class's may be.
            if self.is_iterable(it.ty) {
                return self.for_of_iterable(it, p, out);
            }
        }
        if it.ty == self.cx.ty.str_ {
            it = self.chars_of(it, p.iter_span);
        }
        let elem = match self.cx.ty.array_elem(it.ty) {
            Some(e) => e,
            // `for (const x of boom())`: `x` is `never`, and the loop never runs.
            None if self.cx.ty.is_bottom(it.ty) => it.ty,
            None => {
                self.not_iterable(it.ty, p.iter_span, p.await_each);
                self.cx.ty.error
            }
        };
        let array_pat = matches!(p.pattern.kind, ast::PatternKind::Array { .. });
        // `const [n, ...ps]` of a tuple too: the rest is a tuple of the others.
        let rest = matches!(
            p.pattern.kind,
            ast::PatternKind::Array { rest: Some(_), .. }
        ) && self.tuple_elem(elem, p.span).is_some();
        let by_position = rest
            || self.is_consumable(elem)
            || self.cx.ty.array_rest_of(elem).is_some()
            || self.is_regexp_match(elem);
        let getters = self.calls_getters(p.pattern, elem);
        let by_position = array_pat && by_position;
        let consume = self.consumes(&it, elem);
        if by_position
            || getters
            || self.split_nested(p.pattern, elem).is_some()
            || !consume && self.replaces_held(&p, elem)
        {
            return self.for_of_destructuring(it, p, out);
        }
        self.push_scope_until(p.span.hi);
        let mutable = p.kind == ast::VarKind::Let;
        let ctx = match consume {
            true => BindCtx::Let {
                mutable,
                place: false,
            },
            false => BindCtx::Elem { mutable },
        };
        let binding = self.pattern(p.pattern, elem, ctx);
        let mut again = self.std_number_bindings(&binding, &it, true);
        self.flat_bindings(&binding, Some(p.body), &mut again);
        self.enter_loop(p.label, false);
        let mut b = self.block(p.body);
        b.stmts.splice(0..0, again);
        let label = self.exit_loop().hir_label();
        self.pop_scope();
        let f = S::ForOf {
            label,
            binding: Box::new(binding),
            iter: Box::new(it),
            body: Box::new(b),
            consume,
            share_elems: false,
            elems_stay: false,
        };
        Self::push(out, f, p.span);
    }

    /// `for (kind [a, b] of xs)` over an array of iterables: `for (const <value> of xs) {
    /// kind [a, b] = <value>; body }`, the declaration taking each iterable apart.
    fn for_of_destructuring(&mut self, it: hir::Expr, p: ForOfParts<'_>, out: &mut Vec<hir::Stmt>) {
        let syn = super::consume::Synth::new(p.span, self.f.locals.len());
        let decl = ast::Stmt {
            kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
                kind: p.kind,
                pattern: p.pattern.clone(),
                ty: None,
                init: Some(syn.name(&syn.value)),
                span: p.pattern.span,
                c_const: false,
                c_global: None,
            })),
            span: p.pattern.span,
        };
        let body = ast::Stmt {
            kind: ast::StmtKind::Block(p.body.clone()),
            span: p.body.span,
        };
        let pattern = syn.ident_pat(&syn.value);
        let body = syn.block(vec![decl, body]);
        let parts = ForOfParts {
            kind: ast::VarKind::Const,
            pattern: &pattern,
            body: &body,
            ..p
        };
        self.for_of(it, parts, out);
    }

    fn not_iterable(&mut self, t: TyId, span: Span, is_await: bool) {
        if self.refuse_tuple_rest(t, "`for...of`", span) {
            return;
        }
        let tn = self.cx.display(t);
        let mut d = Diagnostic::error(format!("cannot iterate over a value of type `{tn}`"), span);
        d = match is_await {
            false => d.with_note("`for...of` works on arrays (`T[]`), on `Map`s and classes with an `entries()` method, and on iterables: values with a `[Symbol.iterator]()` method (`implements Iterable<T>`)"),
            true => d.with_note("`for await` works on async iterables: values with a `[Symbol.asyncIterator]()` method (`implements AsyncIterable<T>`, async generators), and on what `for...of` takes (arrays, iterables), awaiting promise elements"),
        };
        if !is_await && self.method_exists(t, ast::SYMBOL_ASYNC_ITERATOR) {
            d = d.with_note(format!(
                "`{tn}` is an async iterable: iterate it with `for await (const x of ...)` in an async function"
            ));
        } else if self.method_exists(t, "next") {
            let key = match is_await {
                true => "[Symbol.asyncIterator]",
                false => "[Symbol.iterator]",
            };
            d = d.with_note(format!(
                "`{tn}` looks like an iterator: iterate the iterable that creates it, or give it a `{key}()` method"
            ));
        }
        self.cx.error(d);
    }

    /// Does `for...of` over the checked `iter` with element type `elem` consume it? When the
    /// array is a temporary (a call result, `await ...`, an array literal — not a place) and
    /// its elements are not Copy, the loop consumes it like Rust's `into_iter()`: each element
    /// is bound owned, so the body may move it (`out.push(x)`).
    fn consumes(&mut self, iter: &hir::Expr, elem: TyId) -> bool {
        // A variable moved into the loop (`for await` over an array of promises) is consumed too.
        // An array read out of a `shared` is no temporary: it is iterated in place, frozen, and its
        // elements bound by reference (velt_vir frozen.rs), where consuming it deep-copied it.
        let temp = !super::places::is_place(iter) && !super::places::frozen_root(iter);
        let owned = temp || matches!(iter.kind, H::Local(_, hir::UseMode::Move));
        owned && !self.cx.ty.is_bottom(elem) && !self.cx.is_copy(elem)
    }

    /// `for (const c of s)` over a string iterates its characters (code points: a surrogate pair
    /// is one), as JS's string iterator: the hook `stringCodePoints(s)`.
    pub(super) fn chars_of(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let ret = self.cx.ty.intern(hir::TyKind::Array(self.cx.ty.str_));
        hooks::string_code_points(ty::Str::of(s)).emit(self, ret, span)
    }

    /// `for (const [k, v] of m)` over a class value iterates `m.entries()`.
    pub(super) fn entries_of(&mut self, recv: hir::Expr, span: Span) -> hir::Expr {
        match self.method_call_hir(recv, "entries", span) {
            Some(e) => e,
            None => self.error_expr(span),
        }
    }
}

/// The name of the element of a `for...of` whose pattern has defaults (no source can spell it).
const ITEM: &str = "<for item>";

/// `for (kind <item> of iter) { kind pattern = <item>; { body } }`: a pattern with defaults or
/// an object rest, which declarations take apart (`pattern_defaults`, `object_rest`). The body
/// stays a block of its own, so it may declare the pattern's names again, as in JavaScript.
fn item_loop(
    kind: ast::VarKind,
    pattern: &ast::Pattern,
    iter: &ast::Expr,
    body: &ast::Block,
    is_await: bool,
    span: Span,
) -> ast::Stmt {
    let at = pattern.span;
    let ident = ast::Ident {
        name: ITEM.into(),
        span: at,
    };
    let item = ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind: ast::PatternKind::Ident(ident.clone()),
        span: at,
    };
    let read = ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Ident(ident),
        span: at,
    };
    let decl = ast::Stmt {
        kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
            kind,
            pattern: pattern.clone(),
            ty: None,
            init: Some(read),
            span: at,
            c_const: false,
            c_global: None,
        })),
        span: at,
    };
    let inner = ast::Stmt {
        kind: ast::StmtKind::Block(body.clone()),
        span: body.span,
    };
    ast::Stmt {
        kind: ast::StmtKind::ForOf {
            kind: ast::VarKind::Const,
            pattern: Box::new(item),
            iter: Box::new(iter.clone()),
            body: ast::Block {
                stmts: vec![decl, inner],
                span: body.span,
            },
            is_await,
        },
        span,
    }
}
