//! Stores through a type that a dynamic value is taken as (#6990): `(e as unknown as Record<string,
//! Undo>)["data"] = u` writes `e`, whatever object that is, and so may fill a field of a dynamic type
//! of it. The value never becomes a dynamic one there, so the store is taken as one in a member of
//! an `any` ([`AnyStore`]).
//!
//! Which types are taken so is known once the program is walked: until then a store in a record or
//! an object type is only noted ([`TypedStore`]), and [`finish`] keeps those that may be of such a
//! value. The type tells, not the way the value took: one passed to a function is seen too.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, Expr, ExprKind as E, Lit, TyId, TyKind};

use super::super::{containers, instances, types};
use super::{AnyStore, FieldKey, Graph, Node, Walk, STORED};

/// A store in a member of a value of type `holder`.
pub(in crate::ownership::local_async) struct TypedStore {
    holder: TyId,
    store: AnyStore,
}

impl Walk<'_, '_> {
    /// The call of std's `f` writes a record: the argument that is stored, or whose entries are, and
    /// the node it goes to on its way.
    pub(super) fn record_store(&mut self, f: DefId, args: &[Expr]) -> Option<(usize, usize)> {
        let (key, at) = match (containers::std_method(self.cx, f)?, args) {
            (("Record", "recordSet"), [_, key, _]) => match &key.kind {
                E::Lit(Lit::Str(s)) => (Some(s.to_string()), 2),
                _ => (None, 2),
            },
            (("Record", m), [_, _]) if m.starts_with("recordExtend") => (None, 1),
            _ => return None,
        };
        let node = self.typed_store(args[0].ty, key, &args[at], None)?;
        Some((at, node))
    }

    /// `value` is stored in `place`, a field of no dynamic type, whose values have node `field` if
    /// they have one: the node it goes to.
    pub(super) fn field_store(
        &mut self,
        place: &Expr,
        value: &Expr,
        field: Option<usize>,
    ) -> Option<usize> {
        let E::Field { base, index, .. } = &place.kind else {
            return field;
        };
        let mut t = base.ty;
        while let TyKind::Option(x, _) | TyKind::Shared(x) = self.cx.ty.kind(t) {
            t = *x;
        }
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return field;
        };
        // An instance of a class has the class's fields, of its types.
        let name = match &self.cx.info[d.0 as usize] {
            DefInfo::Adt(a) if a.kind != AdtKind::Class => a.fields.get(*index as usize),
            _ => None,
        };
        match name.map(|f| f.name.clone()) {
            Some(name) => self.typed_store(t, Some(name), value, field).or(field),
            None => field,
        }
    }

    /// `value` is stored in member `key` of a value of type `holder`; its node: `node`, or one made
    /// here. None where it can't take a function along, or is a dynamic value already.
    fn typed_store(
        &mut self,
        holder: TyId,
        key: Option<String>,
        value: &Expr,
        node: Option<usize>,
    ) -> Option<usize> {
        if self.std || types::is_dynamic(self.cx, value.ty) || !types::carries_fn(self.cx, value.ty)
        {
            return None;
        }
        let n = node.unwrap_or_else(|| {
            let k = self.g.typed_stores.len() as u32;
            let n = self.g.node(Node::TypedStore(k), value.ty);
            self.g.seeds.push((n, STORED, None));
            n
        });
        // The object is told by its type: it crosses where a field of it does.
        let store = AnyStore {
            key,
            value: n,
            object: n,
        };
        let holder = self.cx.ty.opt_payload(holder).unwrap_or(holder);
        self.g.typed_stores.push(TypedStore { holder, store });
        Some(n)
    }
}

/// Keeps the stores in a value of a type that the program takes a dynamic value as, each in the fields
/// it may fill. What std takes one as is an object of its own (`JSON.parse`), or what it was given.
pub(in crate::ownership::local_async) fn finish(cx: &mut Ctx, g: &mut Graph) {
    let stores = std::mem::take(&mut g.typed_stores);
    if stores.is_empty() {
        return;
    }
    let mut taken = FxHashSet::default();
    for (d, t) in g.fn_fields.converted.clone() {
        if (cx.try_fn(d)).is_some_and(|f| cx.scopes[f.module].is_std) {
            continue;
        }
        for t in instances(cx, g, d, t) {
            let t = cx.ty.opt_payload(t).unwrap_or(t);
            taken.extend(types::union_members(cx, t).unwrap_or_else(|| vec![t]));
        }
    }
    let generic: Vec<TyId> = (taken.iter().copied())
        .filter(|&t| types::mentions_param(cx, t))
        .collect();
    for TypedStore { holder, store } in stores {
        let alike = |&t: &TyId| types::same_shape(cx, holder, t, 0);
        let viewed = taken.contains(&holder)
            || match types::mentions_param(cx, holder) {
                true => taken.iter().any(alike),
                false => generic.iter().any(alike),
            };
        if !viewed {
            continue;
        }
        let named = |k: &&FieldKey| store.key.as_ref().is_none_or(|n| n == k.name());
        let fields: Vec<usize> = (g.dyn_fields.iter())
            .filter(|(k, _)| named(k))
            .map(|(_, &n)| n)
            .collect();
        for n in fields {
            g.srcs[n].push((store.value, None));
        }
        g.any_stores.push(store);
    }
}
