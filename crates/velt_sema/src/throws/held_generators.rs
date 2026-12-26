//! The generators a program holds as `any` ([`super::any_calls`]).

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// Does a generator of type arguments `args`, held as `any`, make calls through `any` throw? Its
/// `next()` and `return()` run its body, which throws its `E` (`args[1]`), and its `throw(e)`
/// throws `e` back unless the body catches it. So: when the program calls `next`, `return` or
/// `throw` through `any` by name, with a computed key, or spreads or destructures an `any` (std's
/// hooks call `next()` on its behalf, `ANY_CALL_MODULES`), and either `E` may hold an error or the
/// program calls `throw` or `return` (a body that calls its own `return` through `any` gets
/// JavaScript's `TypeError: Generator is already running`, std/prelude/iter.velt). A program
/// that only holds a generator as `any` (prints it, passes it on) keeps its calls through `any`
/// as they were (#4466). A generator that takes values (an `N`) and a program that calls `next`
/// through `any`: a value its `yield` can't take is a `TypeError`.
pub(super) fn generator_throws(cx: &Ctx, args: &[TyId]) -> bool {
    let names = &cx.method_facts.call_names;
    let calls_throw = names.contains("throw");
    let calls_return = names.contains("return");
    let reached = calls_throw
        || names.contains("next")
        || names.contains("return")
        || cx.method_facts.computed_calls()
        || cx.method_facts.any_iterated;
    let body_throws = args
        .get(1)
        .is_none_or(|&e| !matches!(cx.ty.kind(e), TyKind::Never));
    // A generator that takes values (an `N`): `next(v)` with a `v` its `yield` can't take throws a
    // `TypeError` (std/prelude/iter.velt `nextRejected`).
    let takes_values = (names.contains("next") || cx.method_facts.computed_calls())
        && args
            .get(2)
            .is_some_and(|&n| !matches!(cx.ty.kind(n), TyKind::Never));
    reached && (body_throws || calls_throw || calls_return || takes_values)
}
