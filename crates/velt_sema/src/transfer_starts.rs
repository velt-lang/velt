//! What can start a transfer of a value to another thread, for which sema demands std's transfer
//! map (`Construct::Transfer`, std/lang/hooks/transfer.velt, #3584). The live walk marks the
//! construct with these (`body/lazy_std/live_walk.rs`); velt_vir's `transfer_sites` test checks
//! each place lowering starts a transfer against them, so a site sema does not cover fails there.

use crate::ctx::Ctx;
use crate::hir::{self, DefId, Intrinsic as I, TyId, TyKind};

/// The intrinsics whose call starts a transfer: `spawn` (its arguments, captures and result),
/// sema's `Transfer` of a stored value, `slotPut` / `slotTransfer` (a channel's message),
/// `shared(x)`, and a lock's callback (`Mutex.with` and `RwLock.write`, `RwLock.read`, a shared
/// read), whose result leaves the lock transferred; and an explicit `clone()`, which copies a value
/// that may hold a cycle as a transfer does (velt_vir `may_cycle`, #508).
pub const INTRINSICS: &[I] = &[
    I::Spawn,
    I::SpawnHandled,
    I::Transfer,
    I::SlotPut,
    I::SlotTransfer,
    I::SharedNew,
    I::SharedRead,
    I::LockRead,
    I::MutexWith,
    I::Clone,
];

/// Does a call of `i` start a transfer only for some values ([`by_value`])?
pub(crate) fn told_by_value(i: I) -> bool {
    BY_VALUE.contains(&i)
}

/// Those of [`INTRINSICS`] whose value alone says whether they start one ([`by_value`]): a value
/// with nothing in it that could be reached twice, or from outside it, is moved or copied without
/// the map.
const BY_VALUE: &[I] = &[I::SharedNew, I::SharedRead, I::Clone];

/// For a call of one of [`BY_VALUE`], `Some`: does it start a transfer? Not of a flat value
/// ([`flat`]).
pub(crate) fn by_value(cx: &Ctx, e: &hir::Expr) -> Option<bool> {
    let value = value_of(e)?;
    Some(!value.is_some_and(|t| flat(cx, t)))
}

/// The class of the value of such a call.
pub(crate) fn class_of_value(cx: &Ctx, e: &hir::Expr) -> Option<DefId> {
    match cx.ty.kind(value_of(e)??) {
        TyKind::Adt(d, _) => Some(*d),
        _ => None,
    }
}

/// The type of the value that a call of one of [`BY_VALUE`] is told by.
fn value_of(e: &hir::Expr) -> Option<Option<TyId>> {
    let hir::ExprKind::Call { callee, args } = &e.kind else {
        return None;
    };
    match callee {
        hir::Callee::Intrinsic(i) if told_by_value(*i) => {
            // What a `shared` box is read as is the value in it.
            Some(match i {
                I::SharedRead => Some(e.ty),
                _ => args.first().map(|a| a.ty),
            })
        }
        _ => None,
    }
}

/// Can no value of type `t` hold a reference to an object: a number, a text, a list of them, or an
/// object of a class nothing extends whose fields are numbers and texts? Its object then is all a
/// transfer of it moves or copies.
fn flat(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Array(e) => plain(cx, *e),
        TyKind::Adt(d, args) => {
            let extended = cx.lazy.extended(*d);
            let a = cx.adt(*d);
            args.is_empty()
                && !extended
                && a.is_some_and(|a| {
                    a.base.is_none() && a.fields.iter().all(|f| plain(cx, f.ty) || atomic(cx, f.ty))
                })
        }
        _ => plain(cx, t),
    }
}

/// Is `t` a number, a `bool` or a text, or one of them or nothing?
fn plain(cx: &Ctx, t: TyId) -> bool {
    use TyKind as K;
    match cx.ty.kind(t) {
        K::Int(_) | K::Float(_) | K::Bool | K::Str => true,
        K::Option(some, _) => plain(cx, *some),
        _ => false,
    }
}

/// Is `t` an `Atomic` of a number or a `bool`?
fn atomic(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, args)
        if cx.prelude_adt("Atomic") == Some(*d) && args.iter().all(|&a| plain(cx, a)))
}

/// Does a call of intrinsic `i` start a transfer ([`INTRINSICS`])?
pub fn intrinsic(i: I) -> bool {
    INTRINSICS.contains(&i)
}

/// Does function `f` copy its captures for each call, as for a call on another thread? An async
/// closure that does not share them (velt_vir `async_fn/ctor.rs` `clone_keeping_identity`).
pub fn copies_captures(f: &hir::FnDef) -> bool {
    f.is_async && !f.captures.is_empty() && !f.shares_captures
}
