//! Module constants compared by identity (`===`, `!==`, `Object.is`): kept in the module state,
//! or refused where a new value at each use would make the comparison always false (moved out of
//! `pure_init.rs`, unchanged).

use velt_common::Diagnostic;

use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as H, TyId, TyKind};

/// Can a change through one reference to a value of `t` show through another (an array, a map,
/// an object or class instance, in part)? A copy of such a value would be told from the
/// original; a function, a string or a number would not.
pub(crate) fn mutable_identity(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::FnPtr { .. } | TyKind::Closure(_) => false,
        TyKind::Option(x, _) => mutable_identity(cx, *x),
        // A tuple can be changed in place and is shared, whatever its elements (#5033).
        TyKind::Tuple(_) => true,
        _ => identity_compared(cx, t, 0),
    }
}

/// Does `===` compare values of `t` by identity (in part)?
fn identity_compared(cx: &Ctx, t: TyId, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Array(_) | TyKind::Map(..) => true,
        TyKind::Dyn(..) | TyKind::Shared(_) | TyKind::Promise(..) => true,
        TyKind::Adt(d, _) => cx.adt(d).is_some(),
        TyKind::Option(x, _) => identity_compared(cx, x, depth + 1),
        TyKind::Tuple(xs) => xs.iter().any(|x| identity_compared(cx, *x, depth + 1)),
        _ => false,
    }
}

/// `===`, `!==` or `Object.is` with an operand that is a module constant, or a part of one,
/// compared by identity: the constant is kept in the module state (`crate::kept_consts::keep`),
/// or, where it can't be, is a new value at each use, so the comparison would always be false.
pub(crate) fn check_identity(cx: &mut Ctx, operands: [&Expr; 2]) {
    for e in operands {
        let mut x = e;
        while let H::Upcast(i) | H::WrapSome(i) | H::Cast(i) = &x.kind {
            x = i;
        }
        // A part of a constant (`K.inner === x`) is a part of the one object Node evaluates.
        let part = matches!(x.kind, H::Field { .. });
        let H::Global(d) = crate::body::places::root_expr(x).kind else {
            continue;
        };
        let Some(g) = cx.global(d) else { continue };
        let fresh = g
            .init
            .as_ref()
            .is_some_and(|i| !matches!(i.kind, H::Lit(_) | H::FnRef(..)));
        if !fresh || g.stored || !identity_compared(cx, x.ty, 0) {
            continue;
        }
        let name = g.name.clone();
        // The one object Node evaluates once, kept in the module state.
        if crate::kept_consts::keep(cx, d) {
            continue;
        }
        cx.error(
            Diagnostic::error(
                format!("`{name}` is evaluated at each use, so comparing it by identity is always false"),
                x.span,
            )
            .with_note("module constants are not stored: each use of one computes a new value")
            .with_note(match (part, cx.global(d).is_some_and(|g| matches!(cx.ty.kind(g.ty), TyKind::Array(_)))) {
                (true, _) => "compare a field that identifies it".to_string(),
                (false, true) => format!("compare the elements, or copy it once (`const c = {name}.slice();`) and compare that copy"),
                (false, false) => format!("copy it into a local first (`const c = {name};`) and compare that, or compare a field that identifies it"),
            }),
        );
        return;
    }
}
