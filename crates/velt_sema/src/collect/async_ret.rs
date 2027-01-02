//! The result type an async function declares.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// An async function's declared return type must be `Promise<T>` (omitted: `Promise<void>`).
/// `Promise<Promise<T>>` is `Promise<T>`: a promise never holds another (#6288).
pub(super) fn async_ret(cx: &mut Ctx, mut ret: TyId, sig: &ast::FnSig) -> TyId {
    while let Some(inner) = (cx.ty.promise_payload(ret)).filter(|t| is_promise(cx, *t)) {
        ret = inner;
    }
    if matches!(cx.ty.kind(ret), TyKind::Promise(..)) || cx.ty.is_bottom(ret) {
        return ret;
    }
    if let Some(t) = &sig.ret {
        let found = cx.display(ret);
        cx.error(
            Diagnostic::error(
                "the return type of an async function must be `Promise<T>`",
                t.span,
            )
            .with_note(format!("write `Promise<{found}>`")),
        );
    }
    cx.ty.promise(ret)
}

fn is_promise(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Promise(..))
}
