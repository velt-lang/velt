//! `using` and `await using` declarations (https://veltlang.com/docs/reference/memory/ "Resource cleanup").
//!
//! - `using x = e;` is a `const` whose value must have a `[Symbol.dispose]()` hook (or be
//!   `null`); `using` adds that the value cannot be moved away (`crate::moves`), so the end of
//!   the block is guaranteed. The rest of the block is desugared as TS disposes (`sync_using`):
//!   it runs in a `try` whose `finally` runs the hook as a method call, so an error it throws
//!   goes to the enclosing code (or is inferred into the function's `throws`), and when the
//!   block is left by an error, one the hook throws too leaves as a `SuppressedError` holding
//!   both (`dispose_after`). A value something else still holds keeps its hook for its last
//!   drop (the drop glue, where an error is uncaught), as before. So does one of a generator that
//!   is dropped at a `yield`, where an error has nowhere to go; everywhere else, also where it is
//!   closed, a generator disposes as a function does (`generators.rs` `unless_stopped`).
//!   A value of an interface is disposed as JavaScript does, at the end of the block whoever else
//!   holds it, by a call of the method.
//! - `await using x = e;` with `[Symbol.asyncDispose]()` is desugared the same way: the rest of
//!   the block becomes the body of a `try` whose `finally` awaits `x[Symbol.asyncDispose]()`
//!   (skipped when `x` is `null`), with the same `SuppressedError` when the body threw. The
//!   async method takes `this` by value, so the call consumes `x`; any drop hook of its own runs
//!   when that method returns. Without `[Symbol.asyncDispose]` the declaration falls back to
//!   `[Symbol.dispose]`, like TS.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::FnCx;
use crate::collect::{lookup_method, ASYNC_DISPOSE, DISPOSE};
use crate::hir::{self, StmtKind as S, TyId, TyKind};

/// How a `using` value is cleaned up at the end of its block.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Disposal {
    /// `null`, or a type error already reported: nothing to do.
    Skip,
    /// The `[Symbol.dispose]()` drop hook.
    Sync,
    /// `await x[Symbol.asyncDispose]()`.
    Async,
}

impl FnCx<'_, '_> {
    /// How a `using` value (`await using` when `is_await`) of type `ty` is disposed; `None` when
    /// it cannot be (no hook).
    fn disposal_of(&mut self, ty: TyId, is_await: bool) -> Option<Disposal> {
        let inner = self.cx.ty.core(ty).unwrap_or(ty);
        if self.cx.ty.is_bottom(inner) {
            return Some(Disposal::Skip);
        }
        if let TyKind::Dyn(iface, _) = *self.cx.ty.kind(inner) {
            let has = |name: &str| {
                (self.cx.iface(iface)).is_some_and(|i| i.methods.iter().any(|m| m.name == name))
            };
            return match is_await && has(ASYNC_DISPOSE) {
                true => Some(Disposal::Async),
                false => has(DISPOSE).then_some(Disposal::Sync),
            };
        }
        let TyKind::Adt(d, args) = self.cx.ty.kind(inner).clone() else {
            return None;
        };
        let has = |fx: &mut Self, name: &str| {
            lookup_method(fx.cx, d, &args, name).is_some_and(|f| !f.is_static())
        };
        if is_await && has(self, ASYNC_DISPOSE) {
            return Some(Disposal::Async);
        }
        has(self, DISPOSE).then_some(Disposal::Sync)
    }

    /// Check that a `using` value (`await using` when `is_await`) of type `ty` can be disposed.
    pub(super) fn check_disposable(&mut self, ty: TyId, is_await: bool, span: Span) -> Disposal {
        if let Some(d) = self.disposal_of(ty, is_await) {
            return d;
        }
        let found = self.cx.display(ty);
        let (what, method) = if is_await {
            (
                "await using",
                "`[Symbol.asyncDispose]()` or `[Symbol.dispose]()`",
            )
        } else {
            ("using", "`[Symbol.dispose]()`")
        };
        self.cx.error(
            Diagnostic::error(
                format!("`{what}` needs a value with a {method} method, found `{found}`"),
                span,
            )
            .with_note("declare it with `const` if it needs no cleanup"),
        );
        Disposal::Skip
    }

    /// Is a `using` value of type `ty` disposed by calling its `[Symbol.dispose]()` (`sync_using`):
    /// a class object or an interface value (or `null`) with the hook? The drop glue runs any other's at the end of the
    /// block.
    fn disposes_by_method(&mut self, ty: TyId, is_await: bool) -> bool {
        let inner = self.cx.ty.core(ty).unwrap_or(ty);
        let class = match self.cx.ty.kind(inner) {
            TyKind::Adt(d, _) => self.is_class_def(*d),
            TyKind::Dyn(..) => true,
            _ => false,
        };
        class && self.disposal_of(ty, is_await) == Some(Disposal::Sync)
    }

    /// Notes that the `[Symbol.dispose]()` at `span` is the cleanup, in the `finally` at `stmt`, of
    /// `using` local `local` of type `ty`. An interface's is a call of the method
    /// (`expr/dispose_iface.rs`), which nothing else makes: in a generator closed at a `yield` its
    /// `finally` runs as any other.
    fn note_cleanup(&mut self, ty: TyId, (span, stmt): (Span, Span), local: hir::LocalId) {
        match self.is_iface(ty) {
            true => self.f.iface_disposes.push(span),
            false => {
                self.f.using_disposes.push((span, local));
                self.f.using_finallies.push(stmt);
            }
        }
    }

    /// Is `ty` an interface, or one that may be `null`?
    fn is_iface(&self, ty: TyId) -> bool {
        let inner = self.cx.ty.core(ty).unwrap_or(ty);
        matches!(self.cx.ty.kind(inner), TyKind::Dyn(..))
    }

    /// May a value of interface type `ty` be an instance of a class with the drop hook?
    fn held_hooks(&mut self, ty: TyId) -> bool {
        let inner = self.cx.ty.core(ty).unwrap_or(ty);
        match *self.cx.ty.kind(inner) {
            TyKind::Dyn(iface, _) => !self.hook_classes(iface).is_empty(),
            _ => false,
        }
    }

    /// `using` or `await using` declaration `v` followed by the rest of its block (`rest`).
    pub(super) fn using_decl(
        &mut self,
        v: &ast::VarDecl,
        span: Span,
        rest: &[ast::Stmt],
        out: &mut Vec<hir::Stmt>,
    ) {
        match v.kind {
            ast::VarKind::AwaitUsing => self.await_using(v, span, rest, out),
            _ => self.sync_using(v, span, rest, out),
        }
    }

    /// `using` declaration `v` followed by the rest of its block (`rest`): the rest in a `try`
    /// that disposes of the value on every way out (module docs).
    fn sync_using(
        &mut self,
        v: &ast::VarDecl,
        span: Span,
        rest: &[ast::Stmt],
        out: &mut Vec<hir::Stmt>,
    ) {
        let start = out.len();
        self.var_decl(v, span, out);
        let local = match out.get(start).map(|s| &s.kind) {
            Some(S::Let { local, .. }) => *local,
            _ => return self.stmts_into(rest, out),
        };
        let ty = self.f.locals[local.0 as usize].ty;
        let ast::PatternKind::Ident(name) = &v.pattern.kind else {
            return self.stmts_into(rest, out);
        };
        if !self.disposes_by_method(ty, false) {
            return self.stmts_into(rest, out);
        }
        self.note_cleanup(ty, (v.span, span), local);
        let nullable = self.cx.ty.opt_payload(ty).is_some();
        let cleanup = || dispose_stmt(name, nullable, false, v.span);
        self.dispose_after(rest, cleanup, span, out);
    }

    /// `await using` declaration `v` followed by the rest of its block (`rest`).
    fn await_using(
        &mut self,
        v: &ast::VarDecl,
        span: Span,
        rest: &[ast::Stmt],
        out: &mut Vec<hir::Stmt>,
    ) {
        let start = out.len();
        self.var_decl(v, span, out);
        let local = match out.get(start).map(|s| &s.kind) {
            Some(S::Let { local, .. }) => *local,
            _ => return self.stmts_into(rest, out),
        };
        let ty = self.f.locals[local.0 as usize].ty;
        let disposal = self.check_disposable(ty, true, v.span);
        if !self.f.is_async {
            self.cx.error(
                Diagnostic::error("`await using` is only allowed inside async functions", span)
                    .with_note("mark the enclosing function or arrow `async`"),
            );
        }
        if disposal == Disposal::Skip || !self.f.is_async {
            return self.stmts_into(rest, out);
        }
        let ast::PatternKind::Ident(name) = &v.pattern.kind else {
            return self.stmts_into(rest, out);
        };
        let nullable = self.cx.ty.opt_payload(ty).is_some();
        if disposal == Disposal::Sync {
            // `[Symbol.dispose]()` only: as `using`.
            if !self.disposes_by_method(ty, true) {
                return self.stmts_into(rest, out);
            }
            self.note_cleanup(ty, (v.span, span), local);
            let cleanup = || dispose_stmt(name, nullable, false, v.span);
            return self.dispose_after(rest, cleanup, span, out);
        }
        let both = match self.is_iface(ty) {
            true => self.held_hooks(ty),
            false => self.disposes_by_method(ty, false),
        };
        if both {
            // It has a `[Symbol.dispose]()` too, which TS doesn't run: the async method gets
            // a share, and the object is dropped without the sync hook after it
            // (`dispose_call.rs` `using_drops`).
            match self.is_iface(ty) {
                true => self.f.iface_drops.push(v.span),
                false => self.f.using_drops.push((v.span, local)),
            }
            let cleanup = || async_then_drop(name, nullable, span, v.span);
            return self.dispose_after(rest, cleanup, span, out);
        }
        let cleanup = || dispose_stmt(name, nullable, true, span);
        self.dispose_after(rest, cleanup, span, out);
    }

    /// `rest` followed by the cleanup statement `cleanup` on every way out of it, as TS's
    /// `using` runs it:
    ///
    /// ```text
    /// let <using thrown> = false;
    /// try { rest }
    /// catch (<using error>) {
    ///   <using thrown> = true;
    ///   try { cleanup } catch (<dispose error>) {
    ///     throw new SuppressedError(<dispose error>, <using error>, "An error was …");
    ///   }
    ///   throw <using error>;
    /// } finally {
    ///   if (!<using thrown>) { cleanup }
    /// }
    /// ```
    ///
    /// In a std module the cleanup stands in the `catch` as it is (what it throws is then the
    /// error, as in a `finally`): naming `SuppressedError` there would load it into every program
    /// ([`SUPPRESSED_ERROR`]).
    ///
    /// The `catch` types its error by what `rest` throws and the rethrow keeps that type, so
    /// the function's errors stay precise; a `try` whose body throws nothing gets no `catch`
    /// (`using_tries`), so a hook that cannot throw adds no `SuppressedError`. The names cannot
    /// be written in a program.
    fn dispose_after(
        &mut self,
        rest: &[ast::Stmt],
        cleanup: impl Fn() -> ast::Stmt,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        self.f.using_tries.push(span);
        let b = Build { span };
        let thrown = b.ident("<using thrown>");
        let error = b.ident("<using error>");
        let disposed = b.ident("<dispose error>");
        let flag = ast::VarDecl {
            kind: ast::VarKind::Let,
            pattern: b.pat(&thrown),
            ty: None,
            init: Some(b.expr(ast::ExprKind::Lit(ast::Lit::Bool(false)))),
            span,
            c_const: false,
            c_global: None,
        };
        self.stmt(&b.stmt(ast::StmtKind::Var(Box::new(flag))), out);
        let inner = match self.cx.scopes[self.module].is_std {
            true => cleanup(),
            false => b.stmt(b.or_suppressed(cleanup(), &disposed, &error)),
        };
        let set = b.expr(ast::ExprKind::Assign {
            op: None,
            target: Box::new(b.read(&thrown)),
            value: Box::new(b.expr(ast::ExprKind::Lit(ast::Lit::Bool(true)))),
        });
        let handler = b.block(vec![
            b.stmt(ast::StmtKind::Expr(set)),
            inner,
            b.stmt(ast::StmtKind::Throw(b.read(&error))),
        ]);
        let not_thrown = b.expr(ast::ExprKind::Unary {
            op: ast::UnaryOp::Not,
            expr: Box::new(b.read(&thrown)),
        });
        let finally = b.block(vec![b.stmt(ast::StmtKind::If {
            cond: Box::new(not_thrown),
            then: b.block(vec![cleanup()]),
            els: None,
        })]);
        let body = ast::Block {
            stmts: rest.to_vec(),
            span: rest_span(rest, span),
        };
        let catch = (Some(Box::new(b.pat(&error))), handler);
        self.try_stmt(&body, Some(&catch), Some(&finally), span, out);
    }
}

/// The class a `using` declaration's cleanup throws when the block it leaves threw too
/// (std/lang/suppressed_error), under the name the parser imports it as into a module with a
/// `using` declaration. std's modules don't get it (velt_loader `no_suppressed_error`).
const SUPPRESSED_ERROR: &str = ast::SUPPRESSED_ERROR_CLASS;

/// Its message there, TS's (`__disposeResources`).
const SUPPRESSED_MESSAGE: &str = "An error was suppressed during disposal.";

/// The span the statements after the declaration cover (empty at its end when there are none).
fn rest_span(rest: &[ast::Stmt], decl: Span) -> Span {
    match (rest.first(), rest.last()) {
        (Some(a), Some(b)) => Span::new(a.span.file, a.span.lo, b.span.hi),
        _ => Span::new(decl.file, decl.hi, decl.hi),
    }
}

/// Synthetic AST nodes at one span.
struct Build {
    span: Span,
}

impl Build {
    /// `cleanup`, after `error` was thrown: what it throws itself goes on as
    /// `new SuppressedError(<it>, error, "An error was …")`.
    fn or_suppressed(
        &self,
        cleanup: ast::Stmt,
        disposed: &ast::Ident,
        error: &ast::Ident,
    ) -> ast::StmtKind {
        let suppressed = self.expr(ast::ExprKind::New {
            class: Box::new(ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![self.ident(SUPPRESSED_ERROR)],
                    args: vec![],
                },
                span: self.span,
            }),
            args: vec![
                self.read(disposed),
                self.read(error),
                self.expr(ast::ExprKind::Lit(ast::Lit::Str(SUPPRESSED_MESSAGE.into()))),
            ],
        });
        ast::StmtKind::Try {
            body: Box::new(self.block(vec![cleanup])),
            catch: Some((
                Some(Box::new(self.pat(disposed))),
                self.block(vec![self.stmt(ast::StmtKind::Throw(suppressed))]),
            )),
            finally: None,
        }
    }

    fn expr(&self, kind: ast::ExprKind) -> ast::Expr {
        ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: self.span,
        }
    }

    fn stmt(&self, kind: ast::StmtKind) -> ast::Stmt {
        ast::Stmt {
            kind,
            span: self.span,
        }
    }

    fn block(&self, stmts: Vec<ast::Stmt>) -> ast::Block {
        ast::Block {
            stmts,
            span: self.span,
        }
    }

    fn ident(&self, name: &str) -> ast::Ident {
        ast::Ident {
            name: name.to_string(),
            span: self.span,
        }
    }

    fn read(&self, name: &ast::Ident) -> ast::Expr {
        self.expr(ast::ExprKind::Ident(name.clone()))
    }

    fn pat(&self, name: &ast::Ident) -> ast::Pattern {
        ast::Pattern {
            id: ast::NodeId(u32::MAX),
            kind: ast::PatternKind::Ident(name.clone()),
            span: self.span,
        }
    }
}

/// The cleanup of `using` local `name`: `x[Symbol.dispose]()` at `span`, the declaration's
/// (which `dispose_call.rs` takes as the cleanup), or `await x[Symbol.asyncDispose]()` when
/// `is_await`; inside `if (x != null)` when `x` is nullable. The reads of `x` carry the span of
/// its declared name, which `crate::moves` accepts as a move out of a `using` local.
fn dispose_stmt(name: &ast::Ident, nullable: bool, is_await: bool, span: Span) -> ast::Stmt {
    let b = Build { span };
    let local = || ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Ident(name.clone()),
        span: name.span,
    };
    let method = b.expr(ast::ExprKind::Member {
        object: Box::new(local()),
        prop: b.ident(if is_await { ASYNC_DISPOSE } else { DISPOSE }),
        optional: false,
    });
    let call = b.expr(ast::ExprKind::Call {
        callee: Box::new(method),
        type_args: vec![],
        args: vec![],
        optional: false,
    });
    let call = match is_await {
        true => b.expr(ast::ExprKind::Await(Box::new(call))),
        false => call,
    };
    let stmt = b.stmt(ast::StmtKind::Expr(call));
    if !nullable {
        return stmt;
    }
    let cond = b.expr(ast::ExprKind::Binary {
        op: ast::BinaryOp::NotEq,
        lhs: Box::new(local()),
        rhs: Box::new(b.expr(ast::ExprKind::Lit(ast::Lit::Null))),
    });
    b.stmt(ast::StmtKind::If {
        cond: Box::new(cond),
        then: b.block(vec![stmt]),
        els: None,
    })
}

/// The cleanup of `await using` local `name` of a class with both hooks:
/// `try { await x[Symbol.asyncDispose]() } finally { x[Symbol.dispose]() }`, the second call at
/// `drop_span` (the declaration's), which `dispose_call.rs` takes as the drop of `x` without its
/// sync hook (`using_drops`); inside `if (x != null)` when `x` is nullable.
fn async_then_drop(name: &ast::Ident, nullable: bool, span: Span, drop_span: Span) -> ast::Stmt {
    let b = Build { span };
    let guarded = b.stmt(ast::StmtKind::Try {
        body: Box::new(b.block(vec![dispose_stmt(name, false, true, span)])),
        catch: None,
        finally: Some(Box::new(
            b.block(vec![dispose_stmt(name, false, false, drop_span)]),
        )),
    });
    if !nullable {
        return guarded;
    }
    let local = ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Ident(name.clone()),
        span: name.span,
    };
    let cond = b.expr(ast::ExprKind::Binary {
        op: ast::BinaryOp::NotEq,
        lhs: Box::new(local),
        rhs: Box::new(b.expr(ast::ExprKind::Lit(ast::Lit::Null))),
    });
    b.stmt(ast::StmtKind::If {
        cond: Box::new(cond),
        then: b.block(vec![guarded]),
        els: None,
    })
}

/// The note of a `throws` clause that doesn't allow error `m` (shown as `mn`): add it, or catch
/// it. A `using` declaration's `SuppressedError` (std/lang/suppressed_error) can't be named in a
/// program, so the clause names `Error`, which it is.
pub(crate) fn clause_note(cx: &crate::ctx::Ctx, m: TyId, mn: &str) -> String {
    let suppressed = match cx.ty.kind(m) {
        TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| {
            cx.modules[a.module].path == velt_common::std_module!(lang_suppressed_error)
        }),
        _ => false,
    };
    match suppressed {
        true => "add `Error` to the `throws` clause (the `SuppressedError` a `using` declaration's cleanup throws when its block threw too is an `Error`), or catch it".to_string(),
        false => format!("add `{mn}` to the `throws` clause, or catch it"),
    }
}
