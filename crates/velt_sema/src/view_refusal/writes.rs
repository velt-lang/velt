//! The writes to a field that an expression makes, as [`super`] reads them; and the values made
//! dynamic for one use alone.

use super::{Uses, Write};
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, LocalDef, StmtKind, TyId, TyKind};
use crate::key_order::SPREAD_RESULT;

impl Ctx<'_> {
    /// Does the program store a value that may be of type `to`, which an object's field of type
    /// `from` can't hold as it is, into a field of an interface, whose object's field it may be?
    pub(super) fn setter_stores(&mut self, from: TyId, to: TyId, uses: &Uses) -> bool {
        // The fields the getters read that the source assigns: other setter calls are those of
        // the accessors made for implementations.
        let mut fields = self.object_impls.views.fields.clone();
        let noted = &self.object_impls.views.writes;
        fields.retain(|f| {
            noted
                .iter()
                .any(|(at, n, any)| at.is_none() && !any && n == f)
        });
        let stores = |w: &&Write| w.at.is_none() && fields.contains(&w.name);
        uses.writes.iter().filter(stores).any(|w| match w.value {
            Some(v) if !self.has_type_params(v) => {
                let v = self.view_core(v);
                self.one_type(v, to) && !self.one_type(v, from)
            }
            Some(_) => true,
            None => false,
        })
    }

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
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let mut t = base.ty;
        while let Some(inner) = match self.ty.kind(t) {
            TyKind::Option(inner, _) | TyKind::Shared(inner) => Some(*inner),
            _ => None,
        } {
            t = inner;
        }
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        let name = self.adt(*d)?.fields.get(*index as usize)?.name.clone();
        let w = Write {
            at: Some(t),
            name,
            value: Some(value),
            delete: matches!(&e.kind, E::Assign { value, .. } if absent(value)),
        };
        let spread = matches!(&base.kind, E::Local(l, _)
            if locals.get(l.0 as usize).is_some_and(|l| l.name == SPREAD_RESULT));
        Some(if spread { Err(w) } else { Ok(w) })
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
