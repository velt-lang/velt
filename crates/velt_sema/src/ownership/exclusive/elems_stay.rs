//! Whether a `for...of` body leaves the elements of every array of the loop's element type where
//! they are (`ForOf::elems_stay`). A loop over an array other references reach (velt_vir
//! `for_of_shared`) holds the array itself and, without this, shares each element into its
//! binding, as the body might remove it through another reference (`others.pop()` on the same
//! array). For class instances that removal is the only way the element could go: the array the
//! loop holds keeps the rest alive. So when the body removes or overwrites no element of any
//! array of the element type, and runs no code that might (a call of the program, a hook, an
//! `await` or `yield`), the binding needs no count of its own: a BFS's `for (const nb of
//! cur.neighbors)` binds each neighbor as a plain pointer.

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Expr, ExprKind as E, Intrinsic as I, TyId, TyKind};
use crate::visit_ref;

use super::intrinsic_code::{runs_program_code, Code};

/// Does the body of a loop over elements of type `elem` leave every element of every array of
/// that type in place?
pub(super) fn elems_stay(cx: &Ctx, body: &Block, elem: TyId) -> bool {
    if cx.class_of(elem).is_none() {
        return false;
    }
    let mut stay = true;
    visit_ref::exprs(body, &mut |e| {
        if stay {
            stay = keeps(cx, e, elem);
        }
    });
    stay
}

/// Does `e` itself leave the elements in place (its operands are visited on their own)?
fn keeps(cx: &Ctx, e: &Expr, elem: TyId) -> bool {
    match &e.kind {
        E::Await(_) => false,
        E::Call {
            callee: Callee::Intrinsic(i),
            args,
        } => intrinsic_keeps(cx, *i, args, elem),
        // A function, method or function value of the program: anything may run.
        E::Call { .. } => false,
        // `xs[i] = v` on an array of the element type releases the element it overwrites.
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => match &place.kind {
            E::Index { base, .. } => !holds(cx, base.ty, elem),
            _ => true,
        },
        _ => true,
    }
}

/// Does intrinsic `i` on `args` leave the elements in place? Only one that runs no code of the
/// program, and, on an array of the element type, only one that reads it or adds to it.
fn intrinsic_keeps(cx: &Ctx, i: I, args: &[Expr], elem: TyId) -> bool {
    if matches!(i, I::Yield | I::YieldDelegate | I::YieldNow) {
        return false;
    }
    if !matches!(runs_program_code(i), Code::None) {
        return false;
    }
    match args.first() {
        Some(a) if holds(cx, a.ty, elem) => {
            matches!(i, I::ArrayPush | I::ArrayReserve | I::ArrayLen)
        }
        _ => true,
    }
}

/// Is `t` an array of `elem`?
fn holds(cx: &Ctx, t: TyId, elem: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Array(e) if *e == elem)
}
