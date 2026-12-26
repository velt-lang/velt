//! What a write to a field stores ([`super`]): a setter's call, a `delete`, a value; and the values
//! made dynamic for one use alone.

use super::Write;
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, StmtKind, TyId};

impl Ctx<'_> {
    /// A call of slot `slot` of interface `iface`: a write where it is a setter.
    pub(super) fn setter_write(&self, iface: DefId, slot: u32, args: &[Expr]) -> Option<Write> {
        let (i, slot) = (self.iface(iface)?, slot as usize);
        let name = match i.methods.get(slot) {
            Some(m) => m.name.strip_prefix("set ")?.to_string(),
            // A field's (`Ctx::setter_slot`).
            None => {
                let field = slot.checked_sub(i.methods.len() + i.fields.len())?;
                i.fields.get(field)?.name.clone()
            }
        };
        Some(Write {
            at: None,
            name,
            value: Some(stored(args.last()?)),
            delete: false,
        })
    }
}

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

/// The operands of `e` made an `any` for it alone: of a cast, a comparison or a print.
pub(super) fn spent_dynamics(e: &Expr) -> impl Iterator<Item = &Expr> {
    let args = match &e.kind {
        E::Call {
            callee:
                Callee::Intrinsic(
                    Intrinsic::AnyTo
                    | Intrinsic::AnyStrictEq
                    | Intrinsic::AnyLooseEq
                    | Intrinsic::Print
                    | Intrinsic::PrintErr,
                ),
            args,
        } => args.as_slice(),
        _ => &[],
    };
    args.iter().filter(|a| matches!(a.kind, E::ToDyn { .. }))
}
