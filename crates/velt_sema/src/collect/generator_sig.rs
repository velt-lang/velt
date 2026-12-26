//! Signatures of generators (`function*`, `*name()`; https://veltlang.com/docs/reference/functions/
//! "Generators"): the declared result must be one of the iteration protocol types the prelude's
//! `Generator<T, E>` class provides — `Generator<T, E>`, `Iterator<T, E>` or `Iterable<T, E>` —
//! or for an async generator (`async function*`, `async *name()`) those of `AsyncGenerator<T,
//! E>`: `AsyncGenerator<T, E>`, `AsyncIterator<T, E>` or `AsyncIterable<T, E>`.
//! Without a declared one it is inferred from the body (`body/yield_infer.rs`).
//! Like an async function's `Promise<T, E>`, a written `E` is the same as `throws E`: it moves
//! into the declared `throws`, and the signature keeps the result with `E = never`; a call's
//! result carries the generator's final error type (`body/generators.rs`). Parameters are owned
//! (the generator keeps them until it is done), like an async function's.

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::sigs::owned_async_params;
use crate::ctx::Ctx;
use crate::defs::{DeclaredThrows, FnKind, ParamSig};
use crate::hir::TyId;

/// Check and normalize a generator's signature: returns the result type (with `E = never`) and
/// the declared `throws` (a written `E` joined in).
pub(super) fn generator_sig(
    cx: &mut Ctx,
    kind: FnKind,
    ret: TyId,
    throws: Option<DeclaredThrows>,
    sig: &ast::FnSig,
    ps: &mut [ParamSig],
) -> (TyId, Option<DeclaredThrows>) {
    match kind {
        FnKind::Ctor => cx.err("a constructor cannot be a generator", sig.name.span),
        FnKind::Extern => {}
        _ => owned_async_params(cx, ps),
    }
    // Without one written, its body's `yield`s give it (`body::yield_infer`); a constructor and
    // the like have none.
    if sig.ret.is_none() && ret == cx.ty.error {
        return (ret, throws);
    }
    let Some(args) = generator_args(cx, ret, sig.is_async) else {
        report_bad_result(cx, ret, sig);
        return (cx.ty.error, throws);
    };
    let written = (written_error(sig) || args[1] != cx.ty.never).then_some(args[1]);
    let throws = match (throws, written) {
        (
            Some(DeclaredThrows {
                ty, span, written, ..
            }),
            w,
        ) => Some(DeclaredThrows {
            ty: open(cx, ty, w),
            span,
            from_body: false,
            written,
            by_c: false,
        }),
        (None, Some(e)) => Some(DeclaredThrows {
            ty: open(cx, None, Some(e)),
            span: sig.ret.as_ref().map_or(sig.name.span, |t| t.span),
            from_body: false,
            written: None,
            by_c: false,
        }),
        (None, None) => None,
    };
    let never = cx.ty.never;
    (cx.with_generator_error(ret, never), throws)
}

/// `[T, E]` of the declared result `ret` of a generator function expression
/// (`body/expr/gen_closure.rs`), and whether `E` is written; a bad result is reported.
pub(crate) fn expr_result_args(
    cx: &mut Ctx,
    ret: TyId,
    sig: &ast::FnSig,
) -> Option<(TyId, TyId, bool)> {
    let Some(args) = generator_args(cx, ret, sig.is_async) else {
        report_bad_result(cx, ret, sig);
        return None;
    };
    let written = written_error(sig) || args[1] != cx.ty.never;
    Some((args[0], args[1], written))
}

/// `[T, E]` of a generator result type (`Generator`, `Iterator` or `Iterable`; for an async
/// generator `AsyncGenerator`, `AsyncIterator` or `AsyncIterable`).
/// The errors `a` and `b`, as a written clause has them.
fn open(cx: &mut Ctx, a: Option<TyId>, b: Option<TyId>) -> Option<TyId> {
    let t = cx.join_errors(a, b);
    cx.open_clause(t)
}

fn generator_args(cx: &Ctx, ret: TyId, is_async: bool) -> Option<Vec<TyId>> {
    let (_, args, async_) = cx.generator_result_kind(ret)?;
    (args.len() >= 2 && async_ == is_async).then_some(args)
}

/// Is the error type argument written (`Generator<T, E>`), rather than the default? Also when
/// it is not `never` (`type Gen = Generator<i64, A>`: written in the alias); `never` through an
/// alias counts as the default, and so does TypeScript's `Generator<T, void>` /
/// `Generator<T, TReturn, TNext>` (`crate::ts_protocol`).
fn written_error(sig: &ast::FnSig) -> bool {
    matches!(
        sig.ret.as_ref().map(|t| &t.kind),
        Some(ast::TypeExprKind::Named { args, .. })
            if (args.len() == 2 || args.len() == 3) && !crate::ts_protocol::ts_spelling(args)
    )
}

fn report_bad_result(cx: &mut Ctx, ret: TyId, sig: &ast::FnSig) {
    if cx.ty.is_bottom(ret) {
        return;
    }
    let (what, g, it, able) = match sig.is_async {
        true => (
            "an async generator",
            "AsyncGenerator",
            "AsyncIterator",
            "AsyncIterable",
        ),
        false => ("a generator", "Generator", "Iterator", "Iterable"),
    };
    let Some(t) = &sig.ret else {
        cx.error(
            Diagnostic::error(
                format!("{what} must declare its return type"),
                sig.name.span,
            )
            .with_note(format!(
                "TypeScript allows this (it infers `{g}<T, void, unknown>`); Velt infers it of a function and of a class's method, but not of an interface's; write `{g}<T>`, where `T` is the type of the values it yields"
            )),
        );
        return;
    };
    if let Some((_, _, other)) = cx.generator_result_kind(ret) {
        let (fix, tn) = match other {
            true => (
                "make it an async generator: `async function*` (methods: `async *name()`)",
                "async",
            ),
            false => (
                "drop `async`, or declare the result as `AsyncGenerator<T>`",
                "sync",
            ),
        };
        let found = cx.display(ret);
        cx.error(
            Diagnostic::error(
                format!("{what} must return `{g}<T>`, `{it}<T>` or `{able}<T>`, found the {tn} `{found}`"),
                t.span,
            )
            .with_note(fix),
        );
        return;
    }
    let found = cx.display(ret);
    cx.error(
        Diagnostic::error(
            format!("the return type of {what} must be `{g}<T>`, `{it}<T>` or `{able}<T>`, found `{found}`"),
            t.span,
        )
        .with_note(format!(
            "write `{g}<T>`, where `T` is the type of the values it yields (`{g}<{found}>` if it yields `{found}` values)"
        )),
    );
}
