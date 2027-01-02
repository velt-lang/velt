//! `for await (const x of src)` (https://veltlang.com/docs/reference/control-flow/ "for await...of",
//! docs/internals/design/iteration.md §4), only in async functions and async generators:
//!
//! - over an async iterable (a `[Symbol.asyncIterator]()` method returning an
//!   `AsyncIterator<T, E>`): the protocol loop of `for_iter.rs` with `next()` awaited and, when
//!   the body is left early, `await <iterator>.return()`;
//! - over a direct async generator call (`for await (x of agen(a))`, or a class whose
//!   `[Symbol.asyncIterator]` is an async generator method) the generator's state is embedded
//!   in the enclosing state machine, like an awaited direct call:
//!
//!   ```text
//!   {
//!     let <generator> = GeneratorEmbed(agen(a));
//!     try {
//!       label: while (await AsyncGeneratorResume(<generator>)) {   // rejects with E
//!         const pattern = AsyncGeneratorValue(<generator>);
//!         { body }
//!       }
//!     } finally {
//!       await AsyncGeneratorReturn(<generator>);   // left early: close it; else a no-op
//!     }
//!   }
//!   ```
//!
//! - over a sync source (what `for...of` takes): each value is awaited, as JS awaits each value of
//!   a sync iterable, a promise or not. An array of promises is consumed (its promises move out of
//!   it), so a variable holding one cannot be used after the loop. What the loop waits for is an
//!   async iterator over the sync one (JS's `%AsyncFromSyncIteratorPrototype%`), so its turns are
//!   ([`turns`](FnCx::turns)): two before each round and at the end, the second after a promise
//!   settled; and as many as closing that iterator takes when the loop is left early, one for an
//!   array, two for an iterator with a `return()`. A turn is `await null`, which goes straight on
//!   when the task has nothing else to run.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, SYMBOL_ASYNC_ITERATOR};

use super::for_iter::ForOfParts;
use super::loop_facts::Turns;
use super::{FnCx, LocalKind};
use crate::body::places::{is_place, set_place_mode};
use crate::hir::{self, ExprKind as H, LocalId, StmtKind as S, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// `for await (kind pattern of iter) body` (module docs).
    pub(super) fn for_await(
        &mut self,
        iter: &ast::Expr,
        p: ForOfParts<'_>,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.for_await_allowed(p.span);
        let it = self.for_of_source(iter);
        let it = self.array_union_read(it, crate::body::Want::Borrow, iter.span);
        let elem = self.cx.ty.array_elem(it.ty);
        if elem.is_none() && self.method_exists(it.ty, SYMBOL_ASYNC_ITERATOR) {
            return self.for_await_iterable(it, p, out);
        }
        if !self.f.is_async {
            // Reported already.
            return self.for_of(it, p, out);
        }
        let closing = elem.is_none() && self.gives_generator(&it);
        self.turns(p, closing, out, |s, out| s.for_await_sync(it, p, out));
    }

    /// Over the checked sync source `it` (module docs).
    fn for_await_sync(&mut self, it: hir::Expr, p: ForOfParts<'_>, out: &mut Vec<hir::Stmt>) {
        // Each element of a tuple is awaited, a promise or not.
        if self.tuple_elem(it.ty, p.iter_span).is_some() {
            return self.for_await_promises(it, p, false, out);
        }
        match self.cx.ty.array_elem(it.ty) {
            Some(e) if matches!(self.cx.ty.kind(e), TyKind::Promise(..)) => {
                self.for_await_promises(it, p, true, out)
            }
            // An `any` or `unknown` element may hold a promise (#924): each one is awaited, the
            // array kept (its elements are shared, not moved out).
            Some(e) if self.cx.dynamic(e).is_some() => self.for_await_promises(it, p, false, out),
            // A promise that may be missing, or one among other values (`Promise<T> | null`).
            Some(e) if self.awaited_union(e, p.iter_span).is_some() => {
                self.for_await_promises(it, p, true, out)
            }
            // Bound after the turns: another task may write to the element meanwhile.
            Some(_) if !matches!(p.pattern.kind, ast::PatternKind::Ident(_)) => {
                let (name, pattern) = hidden_value(p.span);
                let value = synth(ast::ExprKind::Ident(name), p.span);
                let mut stmts = vec![turn(p.span), turn(p.span)];
                stmts.extend(bound(&p, value));
                let body = ast::Block {
                    stmts,
                    span: p.body.span,
                };
                let parts = ForOfParts {
                    kind: ast::VarKind::Const,
                    pattern: &pattern,
                    body: &body,
                    ..p
                };
                self.for_of(it, parts, out);
            }
            _ => {
                let promises = self.yields_promises(it.ty, "Iterable")
                    || self.yields_promises(it.ty, "Iterator");
                let mut stmts = vec![turn(p.span)];
                if !promises {
                    stmts.push(turn(p.span));
                }
                let closing = self.f.next_turns.is_some_and(|t| t.inside.is_some());
                stmts.extend(closing.then(|| set_inside(p.span, true)));
                stmts.push(ast::Stmt {
                    kind: ast::StmtKind::Block(p.body.clone()),
                    span: p.body.span,
                });
                stmts.extend(closing.then(|| set_inside(p.span, false)));
                let body = ast::Block {
                    stmts,
                    span: p.body.span,
                };
                self.for_of(it, ForOfParts { body: &body, ..p }, out);
            }
        }
    }

    /// `run`, a loop over a sync source, with the turns JS gives other code at its end and where
    /// it is left early (module docs), `closing` when the source is a generator:
    ///
    /// ```text
    /// let <left> = false, <ran> = false;
    /// try {
    ///   <loop>                         // a `break` in its body: `<left> = true; break;`
    ///   if (!<left>) { await null; await null; <ran> = true; }
    /// } finally {
    ///   // The second only for a generator's `return()`, and only where the body is left.
    ///   if (!<ran>) { await null; if (<inside>) await null; }
    /// }
    /// ```
    fn turns(
        &mut self,
        p: ForOfParts<'_>,
        closing: bool,
        out: &mut Vec<hir::Stmt>,
        run: impl FnOnce(&mut Self, &mut Vec<hir::Stmt>),
    ) {
        let at = Span::new(p.span.file, p.span.lo, p.span.lo);
        let left = self.flag("<left>", at, out);
        let ran = self.flag("<ran>", at, out);
        let inside = closing.then(|| self.flag(&inside_name(p.span), at, out));
        self.push_scope_until(p.span.hi);
        if let Some(l) = inside {
            let names = &mut self.f.scopes.last_mut().expect("ICE: scope stack").names;
            names.insert(inside_name(p.span), l);
        }
        self.f.next_turns = Some(Turns {
            body: p.body.span,
            left,
            inside,
        });
        let mut body = vec![];
        run(self, &mut body);
        self.f.next_turns = None;
        self.pop_scope();
        let mut end = self.turn_stmts(2, p.span);
        end.push(self.set_flag(ran, true, at));
        body.push(self.unless(left, end, at));
        let mut close = self.turn_stmts(1, p.span);
        if let Some(l) = inside {
            let second = self.turn_stmts(1, p.span);
            let cond = self.read_flag(l, at);
            close.push(when(cond, second, at));
        }
        let close = self.unless(ran, close, at);
        let block = |stmts| hir::Block {
            stmts,
            value: None,
            span: at,
        };
        let kind = S::Try {
            body: Box::new(block(body)),
            catch: None,
            finally: Some(Box::new(block(vec![close]))),
        };
        Self::push(out, kind, p.span);
    }

    fn turn_stmts(&mut self, n: usize, at: Span) -> Vec<hir::Stmt> {
        let mut out = vec![];
        for _ in 0..n {
            self.stmt(&turn(at), &mut out);
        }
        out
    }

    /// `let <name> = false`.
    fn flag(&mut self, name: &str, at: Span, out: &mut Vec<hir::Stmt>) -> LocalId {
        let bool_ = self.cx.ty.bool_;
        let l = self.new_local(name, bool_, true, at, LocalKind::Temp);
        let init = Some(self.mk(H::Lit(hir::Lit::Bool(false)), bool_, at));
        Self::push(out, S::Let { local: l, init }, at);
        l
    }

    fn read_flag(&self, l: LocalId, at: Span) -> hir::Expr {
        self.mk(H::Local(l, UseMode::Copy), self.cx.ty.bool_, at)
    }

    /// `<flag> = to;`
    fn set_flag(&self, l: LocalId, to: bool, at: Span) -> hir::Stmt {
        let bool_ = self.cx.ty.bool_;
        let assign = H::Assign {
            place: Box::new(self.mk(H::Local(l, UseMode::BorrowMut), bool_, at)),
            value: Box::new(self.mk(H::Lit(hir::Lit::Bool(to)), bool_, at)),
        };
        hir::Stmt {
            kind: S::Expr(self.mk(assign, self.cx.ty.unit, at)),
            span: at,
        }
    }

    /// `if (!<flag>) { then }`.
    fn unless(&self, flag: LocalId, then: Vec<hir::Stmt>, at: Span) -> hir::Stmt {
        let bool_ = self.cx.ty.bool_;
        let not = H::Unary {
            op: hir::UnOp::Not,
            expr: Box::new(self.read_flag(flag, at)),
        };
        when(self.mk(not, bool_, at), then, at)
    }

    /// Does the checked iterable `it` give a generator, which has a `return()` that ends it? Of an
    /// `Iterable<T>` that is not known.
    fn gives_generator(&mut self, it: &hir::Expr) -> bool {
        let class = self.cx.generator_class();
        let value = matches!(self.cx.ty.kind(it.ty), TyKind::Adt(d, _) if Some(*d) == class);
        let method = self.class_method(it.ty, ast::SYMBOL_ITERATOR);
        value || self.is_generator_call(it) || method.is_some_and(|d| self.is_generator_fn(d))
    }

    /// A `break` (`leaves`) or `continue` of loop `i` at `span`: a `for await` over a sync source
    /// is told so ([`Self::turns`]), but not by the `break` that ends its own loop.
    pub(super) fn note_turns(
        &mut self,
        i: usize,
        leaves: bool,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let Some(t) = self.f.loops[i].turns else {
            return;
        };
        if t.body.lo <= span.lo && span.hi <= t.body.hi {
            match (leaves, t.inside) {
                (true, _) => out.push(self.set_flag(t.left, true, span)),
                (false, Some(l)) => out.push(self.set_flag(l, false, span)),
                (false, None) => {}
            }
        }
    }

    /// `for await` outside async code: an error naming the fix (the loop is checked anyway).
    fn for_await_allowed(&mut self, span: Span) {
        if self.f.is_async {
            return;
        }
        let at = Span::new(span.file, span.lo, span.lo + 3);
        let d = match self.f.yield_ty {
            Some(_) => Diagnostic::error("`for await` is not allowed in a generator", at)
                .with_note("make it an async generator (`async function*`, methods: `async *name()`), whose body can await"),
            None => Diagnostic::error("`for await` is only allowed inside async functions", at)
                .with_note("mark the enclosing function or arrow `async`"),
        };
        self.cx.error(d);
    }

    /// Over the checked async iterable `src` (module docs).
    fn for_await_iterable(&mut self, src: hir::Expr, p: ForOfParts<'_>, out: &mut Vec<hir::Stmt>) {
        if self.is_async_generator_call(&src) || self.delegates_to(&src, &p, true) {
            return self.embedded_loop(src, p, true, out);
        }
        let call = self.method_call_hir(src, SYMBOL_ASYNC_ITERATOR, p.iter_span);
        let Some(call) = call.filter(|c| self.is_async_iterator(c.ty, p.iter_span)) else {
            return self.check_body_only(&p);
        };
        if self.is_async_generator_call(&call) {
            return self.embedded_loop(call, p, true, out);
        }
        self.protocol_loop(call, p, true, false, out);
    }

    /// Over an array of promises: `for (const <promise> of src) { kind pattern = await
    /// <promise>; { body } }`, consuming the array (`consume`; an array of `unknown` values is
    /// kept, each awaited as `await` of an `unknown` is).
    fn for_await_promises(
        &mut self,
        mut src: hir::Expr,
        p: ForOfParts<'_>,
        consume: bool,
        out: &mut Vec<hir::Stmt>,
    ) {
        if consume && is_place(&src) {
            set_place_mode(&mut src, UseMode::Move);
        }
        let (name, pattern) = hidden_value(p.span);
        let at = name.span;
        let promise = synth(ast::ExprKind::Ident(name), at);
        let awaited = synth(ast::ExprKind::Await(Box::new(promise)), at);
        let (value, result) = hidden_result(p.span);
        // Settled a turn before the loop goes on (`turns`).
        let mut stmts = vec![constant(result, awaited, at), turn(at)];
        stmts.extend(bound(&p, synth(ast::ExprKind::Ident(value), at)));
        let body = ast::Block {
            stmts,
            span: p.body.span,
        };
        let parts = ForOfParts {
            kind: ast::VarKind::Const,
            pattern: &pattern,
            body: &body,
            await_each: false,
            ..p
        };
        self.for_of(src, parts, out);
    }

    /// Is `t` (what `[Symbol.asyncIterator]()` returns) an `AsyncIterator<T, E>`? Reports it if
    /// not.
    fn is_async_iterator(&mut self, t: TyId, span: Span) -> bool {
        if self.cx.ty.is_bottom(t) || self.iface_args(t, "AsyncIterator").is_some() {
            return true;
        }
        let tn = self.cx.display(t);
        self.cx.error(
            Diagnostic::error(
                format!("`[Symbol.asyncIterator]()` must return an `AsyncIterator<T>`, found `{tn}`"),
                span,
            )
            .with_note(
                "declare the iterator class with `implements AsyncIterator<T>` and an `async next(): Promise<IteratorResult<T>>` method, or return `AsyncIterator<T>`",
            ),
        );
        false
    }
}

/// The name the element of a loop at `span` has before its pattern is bound, and its pattern.
fn hidden_value(span: Span) -> (ast::Ident, ast::Pattern) {
    hidden("element", span)
}

/// The same of what an element that is a promise settled with.
fn hidden_result(span: Span) -> (ast::Ident, ast::Pattern) {
    hidden("settled", span)
}

fn hidden(what: &str, span: Span) -> (ast::Ident, ast::Pattern) {
    let at = Span::new(span.file, span.lo, span.lo);
    let name = ast::Ident {
        name: format!("<{what}@{}>", span.lo),
        span: at,
    };
    let pattern = ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind: ast::PatternKind::Ident(name.clone()),
        span: at,
    };
    (name, pattern)
}

/// `kind pattern = value; { body }` of the loop `p`.
fn bound(p: &ForOfParts<'_>, value: ast::Expr) -> [ast::Stmt; 2] {
    let at = Span::new(p.span.file, p.span.lo, p.span.lo);
    let bind = declared(p.kind, p.pattern.clone(), value, at);
    let inner = ast::Stmt {
        kind: ast::StmtKind::Block(p.body.clone()),
        span: p.body.span,
    };
    [bind, inner]
}

fn constant(pattern: ast::Pattern, init: ast::Expr, at: Span) -> ast::Stmt {
    declared(ast::VarKind::Const, pattern, init, at)
}

fn declared(kind: ast::VarKind, pattern: ast::Pattern, init: ast::Expr, at: Span) -> ast::Stmt {
    ast::Stmt {
        kind: ast::StmtKind::Var(Box::new(ast::VarDecl {
            kind,
            pattern,
            ty: None,
            init: Some(init),
            span: at,
            c_const: false,
            c_global: None,
        })),
        span: at,
    }
}

/// `await null;`: other code's turn.
fn turn(span: Span) -> ast::Stmt {
    let at = Span::new(span.file, span.lo, span.lo);
    let null = synth(ast::ExprKind::Lit(ast::Lit::Null), at);
    ast::Stmt {
        kind: ast::StmtKind::Expr(synth(ast::ExprKind::Await(Box::new(null)), at)),
        span: at,
    }
}

fn synth(kind: ast::ExprKind, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// `if (cond) { then }`.
fn when(cond: hir::Expr, then: Vec<hir::Stmt>, at: Span) -> hir::Stmt {
    let then = hir::Block {
        stmts: then,
        value: None,
        span: at,
    };
    let kind = S::If {
        cond: Box::new(cond),
        then,
        els: None,
    };
    hir::Stmt { kind, span: at }
}

/// The name of `Turns::inside` of the loop at `span`.
fn inside_name(span: Span) -> String {
    format!("<inside@{}>", span.lo)
}

/// `<inside> = to;`
fn set_inside(span: Span, to: bool) -> ast::Stmt {
    let at = Span::new(span.file, span.lo, span.lo);
    let name = ast::Ident {
        name: inside_name(span),
        span: at,
    };
    let assign = ast::ExprKind::Assign {
        op: None,
        target: Box::new(synth(ast::ExprKind::Ident(name), at)),
        value: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Bool(to)), at)),
    };
    ast::Stmt {
        kind: ast::StmtKind::Expr(synth(assign, at)),
        span: at,
    }
}
