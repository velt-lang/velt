//! Type parameters that only stand in a mapped type over their own keys, as the `S` of
//! `combineReducers<S>(reducers: { [K in keyof S]: Reducer<S[K]> })` (#8336).

use velt_syntax::ast::{TypeExpr, TypeExprKind};

use crate::body::expr::error_slots::occurs_plain;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind, TyOp};

impl Ctx<'_> {
    /// Is `t` a deferred mapped type over the keys of type parameter `k`: `{ [P in keyof S]: … }`,
    /// `Partial<S>`, or an alias of one?
    fn maps_keys_of(&self, t: TyId, k: u32) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let (form, name) = match self.ty.kind(t) {
            TyKind::Op(TyOp::Inline(i), args) => {
                let inline = &self.type_level.inline;
                let Some(at) = self.is_at(args, k) else {
                    return false;
                };
                (inline.form_ty(*i), inline.form_param(*i, at))
            }
            TyKind::Op(TyOp::Alias(a), args) => {
                let alias = &self.aliases[*a as usize];
                let own = self
                    .is_at(args, k)
                    .and_then(|at| at.checked_sub(alias.outer.len()));
                let name = own.and_then(|at| alias.decl.generics.get(at));
                (&alias.decl.ty, name.map(|g| g.name.name.as_str()))
            }
            _ => return false,
        };
        name.is_some_and(|name| over_keys_of(form, name))
    }

    /// Is type parameter `k`, which no argument (`given`: their types) fixed, only in a mapped type
    /// over its keys, in one of the parameters' types `tys`? It is `unknown` then, which has no
    /// keys, when each such argument is left out or has no fields, and else `slot` stays open, so that
    /// the call says that it can't be inferred.
    pub(crate) fn open_mapped_slot(
        &mut self,
        slot: &mut Option<TyId>,
        tys: &[TyId],
        given: &[TyId],
        k: u32,
    ) -> bool {
        let mapped: Vec<usize> = (0..tys.len())
            .filter(|&i| self.maps_keys_of(tys[i], k))
            .collect();
        if mapped.is_empty() || tys.iter().any(|&t| occurs_plain(self, t, k)) {
            return false;
        }
        let nothing = mapped.iter().all(|&i| {
            given.get(i).is_none_or(|&t| {
                let t = self.ty.opt_payload(t).unwrap_or(t);
                t == self.ty.unit
                    || (self.relatable_fields(t)).is_some_and(|fields| fields.is_empty())
            })
        });
        let unknown = self.any.filter(|_| nothing).map(|d| d.unknown);
        *slot = unknown.map(|d| self.ty.intern(TyKind::Dyn(d, vec![])));
        true
    }

    /// Where type parameter `k` itself is among `args`.
    fn is_at(&self, args: &[TyId], k: u32) -> Option<usize> {
        args.iter()
            .position(|a| matches!(self.ty.kind(*a), TyKind::Param(p) if *p == k))
    }
}

/// Is `form` a mapped type over the keys of the type `name` says?
fn over_keys_of(form: &TypeExpr, name: &str) -> bool {
    let named = |t: &TypeExpr| {
        matches!(&t.kind, TypeExprKind::Named { path, args }
            if args.is_empty() && matches!(path.as_slice(), [n] if n.name == name))
    };
    match &form.kind {
        TypeExprKind::Mapped(m) => {
            matches!(&m.source.kind, TypeExprKind::KeyOf(x) if named(x))
        }
        TypeExprKind::Named { path, args } => {
            let utility = |n: &str| matches!(n, "Partial" | "Required" | "Readonly");
            matches!(path.as_slice(), [n] if utility(&n.name))
                && matches!(args.as_slice(), [a] if named(a))
        }
        _ => false,
    }
}
