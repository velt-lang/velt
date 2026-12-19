//! Whether a `for...of` body leaves the elements of every array of the loop's element type where
//! they are (`ForOf::elems_stay`). A loop over an array other references reach (velt_vir
//! `for_of_shared`) holds the array itself and, without this, shares each element into its
//! binding, as the body might remove it through another reference (`others.pop()` on the same
//! array). For class instances that removal is the only way the element could go: the array the
//! loop holds keeps the rest alive. So when the body removes or overwrites no element of any
//! array that may hold them, and runs no code that might (a call of the program, a hook, an
//! `await` or `yield`), the binding needs no count of its own: a BFS's `for (const nb of
//! cur.neighbors)` binds each neighbor as a plain pointer.

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Expr, ExprKind as E, Intrinsic as I, TyId, TyKind};
use crate::visit_ref;

use super::intrinsic_code::{runs_program_code, Code};

/// Does the body of a loop over class instances of type `elem` leave every element of every
/// array that may hold them in place?
pub(super) fn elems_stay(cx: &Ctx, body: &Block, elem: TyId) -> bool {
    if cx.class_of(elem).is_none() {
        return false;
    }
    let mut stay = true;
    visit_ref::exprs(body, &mut |e| {
        if stay {
            stay = keeps(cx, e, false);
        }
    });
    stay
}

/// Does `e` itself leave the elements in place (its operands are visited on their own)? With
/// `fields`, also every object a field refers to (`super::cursor_lets`): no field of a type that
/// is not a plain value is written.
pub(super) fn keeps(cx: &Ctx, e: &Expr, fields: bool) -> bool {
    match &e.kind {
        // A constructor is code of the program.
        E::Await(_) | E::New { .. } => false,
        E::Call {
            callee: Callee::Intrinsic(i),
            args,
        } => intrinsic_keeps(cx, *i, args),
        // A function, method or function value of the program: anything may run.
        E::Call { .. } => false,
        // `xs[i] = v` on an array that may hold the element releases the element it overwrites.
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => match &place.kind {
            E::Index { base, .. } => !may_hold(cx, base.ty),
            E::Field { .. } if fields => plain(cx, place.ty),
            _ => true,
        },
        _ => true,
    }
}

/// Does intrinsic `i` on `args` leave the elements in place? Only one that runs no code of the
/// program, and, on an array that may hold the elements, only one that reads it or adds to it.
fn intrinsic_keeps(cx: &Ctx, i: I, args: &[Expr]) -> bool {
    if matches!(i, I::Yield | I::YieldDelegate | I::YieldNow) {
        return false;
    }
    if !matches!(runs_program_code(i), Code::None) || writes_memory(i) {
        return false;
    }
    match args.first() {
        Some(a) if may_hold(cx, a.ty) => {
            matches!(i, I::ArrayPush | I::ArrayReserve | I::ArrayLen)
        }
        _ => true,
    }
}

/// May `t` be an array holding an element of the loop? Any array of elements that are not plain
/// values: the same array may be seen under a wider element type (`(N | null)[]`, an interface,
/// `any[]`).
fn may_hold(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Array(e) => !plain(cx, *e),
        _ => false,
    }
}

/// Is `t` a plain value, which refers to no object?
fn plain(cx: &Ctx, t: TyId) -> bool {
    matches!(
        cx.ty.kind(t),
        TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Simd(_)
    )
}

/// Does `i` write memory by address or move a value out of a slot (std's low-level code), where
/// an element might be released without an array operation?
fn writes_memory(i: I) -> bool {
    matches!(
        i,
        I::PtrWrite
            | I::AddressStore
            | I::AddressCopy
            | I::AddressAtomicStore
            | I::AddressAtomicRmw
            | I::AddressAtomicCas
            | I::AddressAtomicCasWeak
            | I::RawFree
            | I::RawRealloc
            | I::SlotPut
            | I::SlotStore
            | I::SlotTake
            | I::SlotTransfer
            | I::SlotForget
    )
}
