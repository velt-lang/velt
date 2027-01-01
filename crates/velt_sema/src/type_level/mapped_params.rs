//! Type parameters that only stand in a mapped type over their own keys, as the `S` of
//! `combineReducers<S>(reducers: { [K in keyof S]: Reducer<S[K]> })` (#8336), which TypeScript infers
//! from the fields of the argument: each says what `S[K]` is.

use velt_syntax::ast::{TypeExpr, TypeExprKind};

use velt_common::Span;

use super::relate::Slots;
use super::INFER_BASE;
use crate::anon::ShapeField;
use crate::any::Dynamic;
use crate::body::expr::error_slots::occurs_plain;
use crate::ctx::Ctx;
use crate::hir::{Nothing, TyId, TyKind, TyOp};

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

    /// Gives each type parameter still open in `slots` that one of the parameters' types `tys` maps
    /// over the keys of what the fields of its argument (`given`: their types) say. After all
    /// others: an argument of type `S` itself decides before one of type `Partial<S>`.
    pub(crate) fn mapped_slots(
        &mut self,
        slots: &mut [Option<TyId>],
        tys: &[TyId],
        given: &[TyId],
        module: usize,
    ) {
        for (&ty, &arg) in tys.iter().zip(given) {
            for k in 0..slots.len() {
                if slots[k].is_none() && self.maps_keys_of(ty, k as u32) {
                    let before = self.diags.len();
                    self.slot_from_fields(slots, (ty, arg), k, module);
                    self.diags.truncate(before);
                }
            }
        }
    }

    /// Slot `k` from the fields of `arg`, given for the mapped type `ty` over `k`'s keys: the mapped
    /// type is made of an object type whose fields are placeholders, and each field of `arg` related
    /// to the one it gives. A field that says nothing is `unknown`. Type parameters beside `k` in
    /// `ty` that are open too take what was found for them.
    fn slot_from_fields(
        &mut self,
        slots: &mut [Option<TyId>],
        (ty, arg): (TyId, TyId),
        k: usize,
        module: usize,
    ) -> Option<()> {
        let ty = self.ty.opt_payload(ty).unwrap_or(ty);
        let arg = self.ty.opt_payload(arg).unwrap_or(arg);
        if self.dynamic(arg) == Some(Dynamic::Any) {
            slots[k] = Some(arg);
            return Some(());
        }
        let fields = self.relatable_fields(arg)?;
        let (n, own) = (slots.len(), fields.len());
        let mut known: Vec<Option<TyId>> = (slots.iter().enumerate())
            .map(|(j, t)| t.or_else(|| Some(self.ty.param(INFER_BASE + (own + j) as u32))))
            .collect();
        let open: Vec<ShapeField> = (fields.iter().enumerate())
            .map(|(i, f)| ShapeField::plain(&f.name, self.ty.param(INFER_BASE + i as u32)))
            .collect();
        known[k] = Some(self.anon_type_with(&open, module));
        let TyKind::Op(op, args) = self.ty.kind(ty).clone() else {
            return None;
        };
        let args: Vec<TyId> = (args.into_iter())
            .map(|a| self.subst_known(a, &known))
            .collect();
        let mapped = match op {
            TyOp::Inline(i) => self.reduce_inline(i, args, Span::DUMMY),
            TyOp::Alias(a) => self.alias_body(a, args, Span::DUMMY),
            _ => return None,
        };
        let mapped = self.relatable_fields(mapped)?;
        let mut found = Slots::new(own + n);
        let mut out = fields.clone();
        for (f, out) in fields.iter().zip(&mut out) {
            let Some(m) = mapped.iter().find(|m| m.name == f.name) else {
                continue;
            };
            // What the mapped type adds (`Partial`) isn't the type parameter's own.
            out.optional &= !m.optional;
            out.readonly &= !m.readonly;
            let to = match f.optional || m.optional {
                true => self.union_with(&[m.ty], Some(Nothing::Undefined), Span::DUMMY),
                false => m.ty,
            };
            self.relate(f.ty, to, &mut found);
        }
        let found = self.finish_slots(found, module, Span::DUMMY).ok()?;
        let (of_fields, of_slots) = found.split_at(own);
        let unknown = self.ty.intern(TyKind::Dyn(self.any?.unknown, vec![]));
        for (out, t) in out.iter_mut().zip(of_fields) {
            out.ty = t.unwrap_or(unknown);
        }
        for (slot, t) in slots.iter_mut().zip(of_slots) {
            *slot = slot.or(*t);
        }
        slots[k] = Some(self.anon_type_with(&out, module));
        Some(())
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
