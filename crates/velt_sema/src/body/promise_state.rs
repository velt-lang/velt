//! Promises that module state holds (`driver::ensure_global`).

use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// Module state cannot start as a promise: it is initialized before `main` runs, outside async
/// code, where a promise does not start until something awaits it (in Node it starts at once). A
/// variable that starts as `undefined` or `null` may hold one that a task puts there (`p ??=
/// open()`), as a class, an array or a `Map` in module state may: each read is another holder of
/// the shared promise (#212), and the tasks that use module state run one at a time.
pub(crate) fn promise_in_state(
    cx: &mut Ctx,
    d: DefId,
    ty: crate::hir::TyId,
    span: velt_common::Span,
) {
    let init = match &cx.info[d.0 as usize] {
        DefInfo::Global(g) => g.src.init,
        _ => None,
    };
    let empty = init.is_none_or(|e| {
        matches!(
            e.kind,
            ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined)
        )
    });
    if empty || !holds_promise_by_value(cx, ty, 0) {
        return;
    }
    cx.state_refused.push(d);
    let name = cx.global(d).map(|g| g.name.clone()).unwrap_or_default();
    let shown = cx.display(ty);
    cx.error(
        velt_common::Diagnostic::error(
            format!("module-level `{name}` holds a promise (`{shown}`): module state cannot start as one"),
            span,
        )
        .with_note("module state is initialized before `main` runs, outside async code, where a promise would not start until something awaits it")
        .with_note("let it start empty (`let p: Promise<T> | undefined`) and start the work where it is needed (`p ??= work()`), or start it in `main` and pass the promise, or its result, on"),
    );
}

/// Does a value of `t` hold a promise itself (not behind a class, an array or a `Map`, which
/// tasks fill as they run)?
pub(crate) fn holds_promise_by_value(cx: &Ctx, t: crate::hir::TyId, depth: u32) -> bool {
    use crate::hir::{AdtKind, TyKind};
    if depth > 8 {
        return false;
    }
    match cx.ty.kind(t) {
        TyKind::Promise(..) => true,
        TyKind::Option(x, _) => holds_promise_by_value(cx, *x, depth + 1),
        TyKind::Tuple(xs) => xs.iter().any(|x| holds_promise_by_value(cx, *x, depth + 1)),
        // An object literal type or a struct holds its fields inline.
        TyKind::Adt(d, args) => match cx.adt(*d) {
            Some(a) if matches!(a.kind, AdtKind::Anon | AdtKind::Struct) => {
                a.fields.iter().any(|f| {
                    let t = match cx.ty.kind(f.ty) {
                        TyKind::Param(i) => args.get(*i as usize).copied().unwrap_or(f.ty),
                        _ => f.ty,
                    };
                    holds_promise_by_value(cx, t, depth + 1)
                })
            }
            _ => false,
        },
        _ => false,
    }
}
