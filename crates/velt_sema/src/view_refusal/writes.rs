//! The writes to the fields of objects that a program's code makes (`crate::view_refusal`).

use super::Write;
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalDef, StmtKind, TyId, TyKind};
use crate::key_order::SPREAD_RESULT;

impl Ctx<'_> {
    /// The write `e` makes, if it is one; `Err` for one that fills the new object of a spread
    /// (`{ ...r }`, a local of `locals`), which nothing else holds yet (`spread_posts.rs`).
    pub(super) fn field_write(
        &self,
        e: &Expr,
        locals: &[LocalDef],
    ) -> Option<Result<Write, Write>> {
        let back = || self.object_impls.views.write_backs.contains(&e.span);
        let (place, value) = match &e.kind {
            E::Call { .. } if back() => return None,
            E::Assign { place, value } => (place, stored(value)),
            E::CompoundAssign { place, .. } => (place, place.ty),
            E::Call {
                callee: Callee::Dyn { slot, .. },
                args,
            } => {
                let TyKind::Dyn(i, _) = self.ty.kind(args.first()?.ty) else {
                    return None;
                };
                return self.setter_write(*i, *slot, args).map(Ok);
            }
            E::Call {
                callee: Callee::ParamMethod { iface, slot, .. },
                args,
            } => return self.setter_write(*iface, *slot, args).map(Ok),
            _ => return None,
        };
        let mut place = &**place;
        while let E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) =
            &place.kind
        {
            place = x;
        }
        let (t, name) = self
            .field_place(place)
            .filter(|p| self.is_object_type(p.0))?;
        let E::Field { base, .. } = &place.kind else {
            return None;
        };
        let w = Write {
            at: Some(t),
            name,
            value: Some(value),
            delete: matches!(&e.kind, E::Assign { value, .. } if absent(value)),
            span: e.span,
        };
        let spread = matches!(&base.kind, E::Local(l, _)
            if locals.get(l.0 as usize).is_some_and(|l| l.name == SPREAD_RESULT));
        Some(if spread { Err(w) } else { Ok(w) })
    }

    /// The type and the field's name of `e`, a field of an object or of an instance.
    pub(super) fn field_place(&self, e: &Expr) -> Option<(TyId, String)> {
        let E::Field { base, index, .. } = &e.kind else {
            return None;
        };
        self.field_name(base.ty, *index)
    }

    /// The object or instance type `t` holds, and the name of its field `index`.
    pub(super) fn field_name(&self, mut t: TyId, index: u32) -> Option<(TyId, String)> {
        while let Some(inner) = match self.ty.kind(t) {
            TyKind::Option(inner, _) | TyKind::Shared(inner) => Some(*inner),
            _ => None,
        } {
            t = inner;
        }
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        let name = self.adt(*d)?.fields.get(index as usize)?.name.clone();
        Some((t, name))
    }

    /// A call of slot `slot` of interface `iface`: a write where it is a setter.
    fn setter_write(&self, iface: DefId, slot: u32, args: &[Expr]) -> Option<Write> {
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
            span: args.last()?.span,
        })
    }
}

/// Is `e` what `delete o.f` stores?
fn absent(e: &Expr) -> bool {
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
fn stored(e: &Expr) -> TyId {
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
