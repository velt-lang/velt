//! The value a write to a field stores (`Ctx::field_write`).

use crate::hir::{Callee, Expr, ExprKind as E, Intrinsic, StmtKind, TyId};

/// Is `e` what `delete o.f` stores?
pub(super) fn absent(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::FieldAbsent),
            ..
        }
    )
}

/// The type of the value `e` stores, out of the option or the union it is wrapped in, and out of the
/// temporary it waits in for the test of a frozen mark (`FnCx::frozen_after_value`).
pub(super) fn stored(e: &Expr) -> TyId {
    match &e.kind {
        E::Block(b) => match b.value.as_deref() {
            Some(v) => {
                let init = (b.stmts.iter()).find_map(|s| match (&s.kind, &v.kind) {
                    (StmtKind::Let { local, init }, E::Local(l, _)) if local == l => init.as_ref(),
                    _ => None,
                });
                stored(init.unwrap_or(v))
            }
            None => e.ty,
        },
        E::WrapSome(inner) => stored(inner),
        E::Variant { args, .. } if args.len() == 1 => stored(&args[0]),
        _ => e.ty,
    }
}
