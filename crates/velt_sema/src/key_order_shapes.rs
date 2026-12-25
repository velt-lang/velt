//! The key orders (`crate::key_order`, #1593) of an anonymous object type under type parameters
//! (`{ t: T; w?: number }`), for the types its instances are. Lowering lays out an instance as
//! the one type of its shape (velt_vir `Cx::canon`): `{ t: T }` at `T = number` is the
//! definition a written `{ t: number }` has, or, when the program writes no such type, the first
//! generic one it meets. An order noted in a generic body names the generic definition, so
//! each definition an instance of it may be takes the order too ([`shape_orders`]), else the
//! instance's objects list their keys as declared.
//!
//! Which instances the program makes is known only to lowering, after the layouts are settled:
//! every definition with the same keys whose field types a type argument could make equal
//! counts ([`Shapes::related`]). One too many costs an order its objects didn't need, never a
//! wrong one.
//!
//! A function with properties seen as one whose call can't be made (`body/expr/never_call.rs`) is
//! one box at two definitions with the same keys, and with it every other one seen as that type:
//! where a program has such a type, the definitions with its keys take each other's orders, so
//! that all of them carry the order word or none does.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// A shape's keys in order, each with whether it is optional.
type Keys<'a> = Vec<(&'a str, bool)>;

/// The program's anonymous object types by their keys.
pub(crate) struct Shapes<'a> {
    cx: &'a Ctx<'a>,
    by_keys: FxHashMap<Keys<'a>, Vec<DefId>>,
    /// The keys of the types whose call can't be made (module docs).
    never_calls: FxHashSet<Keys<'a>>,
}

impl<'a> Shapes<'a> {
    pub(crate) fn new(cx: &'a Ctx<'_>) -> Shapes<'a> {
        let mut defs: Vec<DefId> = cx.anon.values().copied().collect();
        defs.sort_unstable();
        let mut by_keys: FxHashMap<Keys<'a>, Vec<DefId>> = FxHashMap::default();
        let mut generic: FxHashSet<Keys<'a>> = FxHashSet::default();
        let mut never_calls: FxHashSet<Keys<'a>> = FxHashSet::default();
        for &d in &defs {
            if let Some(k) = keys(cx, d).filter(|_| is_generic(cx, d)) {
                generic.insert(k);
            }
            if let Some(k) = keys(cx, d).filter(|_| takes_only_never(cx, d)) {
                never_calls.insert(k);
            }
        }
        let related = |k: &Keys<'a>| generic.contains(k) || never_calls.contains(k);
        for d in defs {
            if let Some(k) = keys(cx, d).filter(related) {
                by_keys.entry(k).or_default().push(d);
            }
        }
        Shapes {
            cx,
            by_keys,
            never_calls,
        }
    }

    /// The other definitions an instance of anonymous type `d` may be, or whose instances may be
    /// `d` (module docs).
    pub(crate) fn related(&self, d: DefId) -> Vec<DefId> {
        let own = keys(self.cx, d);
        let one_box = own.as_ref().is_some_and(|k| self.never_calls.contains(k));
        let same = own.and_then(|k| self.by_keys.get(&k));
        let mut out = same.cloned().unwrap_or_default();
        out.retain(|&e| {
            e != d
                && (one_box || is_generic(self.cx, d) || is_generic(self.cx, e))
                && self.may_be_one(d, e)
        });
        out
    }

    /// Could type arguments make every field of `a` and `b` (the same keys) of one type?
    fn may_be_one(&self, a: DefId, b: DefId) -> bool {
        let fields = |d: DefId| self.cx.adt(d).map_or(&[][..], |x| x.fields.as_slice());
        (fields(a).iter().zip(fields(b))).all(|(f, g)| self.may_be_one_type(f.ty, g.ty))
    }

    /// `false` only for types no argument and no erasure (`crate::readonly`) makes one: two
    /// different primitives, or object types with other keys.
    fn may_be_one_type(&self, a: TyId, b: TyId) -> bool {
        use TyKind::{Bool, Float, Int, Option, Str};
        match (self.cx.ty.kind(a), self.cx.ty.kind(b)) {
            (Option(x, _), Option(y, _)) => self.may_be_one_type(*x, *y),
            (Int(_) | Float(_) | Bool | Str, Int(_) | Float(_) | Bool | Str) => a == b,
            (TyKind::Adt(x, _), TyKind::Adt(y, _)) => {
                x == y
                    || match (keys(self.cx, *x), keys(self.cx, *y)) {
                        (Some(k), Some(l)) => k == l,
                        _ => true,
                    }
            }
            _ => true,
        }
    }
}

/// The keys of `d`, when it is an anonymous object type.
fn keys<'a>(cx: &'a Ctx<'_>, d: DefId) -> Option<Keys<'a>> {
    let a = cx.adt(d).filter(|a| a.kind == AdtKind::Anon)?;
    Some((a.fields.iter().map(|f| (f.name.as_str(), f.optional))).collect())
}

/// Is `d` a function with properties whose call takes only `never`?
fn takes_only_never(cx: &Ctx, d: DefId) -> bool {
    let call = (cx.adt(d))
        .and_then(|a| a.fields.first())
        .filter(|f| f.name == crate::callables::CALL_FIELD);
    call.is_some_and(|f| {
        matches!(cx.ty.kind(f.ty), TyKind::FnPtr { params, .. }
            if !params.is_empty() && params.iter().all(|&p| p == cx.ty.never))
    })
}

fn is_generic(cx: &Ctx, d: DefId) -> bool {
    cx.adt(d).is_some_and(|a| a.generics.len() > 0)
}

/// The entries (`hir::Program::key_orders`) the types related to the ones `entries` are noted for
/// take (module docs). The keys are the same, so the field indices stay. They go both ways: a
/// spread in a generic body names its source's generic definition (`key_order::SPREAD_PLAN`), whose
/// order must be the one of the instance it reads, or each object's own when that is.
pub(crate) fn shape_orders(cx: &Ctx, entries: &[(DefId, Vec<u32>)]) -> Vec<(DefId, Vec<u32>)> {
    if entries.is_empty() {
        return vec![];
    }
    let shapes = Shapes::new(cx);
    if shapes.by_keys.is_empty() {
        return vec![];
    }
    let mut noted: FxHashMap<DefId, FxHashSet<&[u32]>> = FxHashMap::default();
    for (d, order) in entries {
        noted.entry(*d).or_default().insert(order);
    }
    let mut out: FxHashSet<(DefId, &[u32])> = FxHashSet::default();
    for (d, orders) in &noted {
        for r in shapes.related(*d) {
            out.extend(orders.iter().map(|o| (r, *o)));
        }
    }
    let mut out: Vec<_> = out.into_iter().map(|(d, o)| (d, o.to_vec())).collect();
    out.sort_unstable();
    out
}

impl Ctx<'_> {
    /// Notes the order of the object a spread of values known only per instantiation builds
    /// (`{ ...p, a: 1 }` with `p: P`, `crate::generic_spread`): object type `into`, from its
    /// parts' types, as `note_spread_plan` notes a spread's whose sources' types are known.
    /// Lowering reads the parts themselves (velt_vir `parts_word`).
    ///
    /// The type is reduced once for the program, wherever it is first met. So the order is the
    /// type's: it stays when that is in a trial that is undone, or in a body checked again, whose
    /// next check finds the type reduced.
    pub(crate) fn note_parts_order(&mut self, parts: &[TyId], into: TyId) {
        let orders = self.parts_order(parts, into);
        match self.rechecks.is_empty() {
            true => self.key_orders.extend(orders),
            false => self.rec.type_orders.extend(orders),
        }
    }

    /// The entries of `Ctx::key_orders` for an object of type `into` built from `parts`.
    pub(crate) fn parts_order(&mut self, parts: &[TyId], into: TyId) -> Vec<(DefId, Vec<u32>)> {
        use crate::key_order::{NO_LOCAL, OPTIONAL_WRITE, PLAN_SOURCE, SPREAD_PLAN};
        let TyKind::Adt(r, _) = *self.ty.kind(into) else {
            return vec![];
        };
        let Some(n) = self.adt(r).filter(|a| a.kind != AdtKind::Class) else {
            return vec![];
        };
        let names: Vec<String> = n.fields.iter().map(|f| f.name.clone()).collect();
        if names.len() < 2 {
            return vec![];
        }
        let mut out = vec![SPREAD_PLAN];
        // The keys an earlier part may lack, and whether a later one adds such a key.
        let (mut added, mut maybe) = (vec![false; names.len()], vec![false; names.len()]);
        let mut varies = false;
        for &p in parts {
            let TyKind::Adt(d, _) = *self.ty.kind(self.ty.opt_payload(p).unwrap_or(p)) else {
                continue;
            };
            let Some(a) = self.adt(d) else {
                continue;
            };
            let class = a.kind == AdtKind::Class;
            let mut pairs = vec![];
            for (j, f) in a.fields.iter().enumerate() {
                let Some(i) = names.iter().position(|x| *x == f.name) else {
                    continue;
                };
                varies |= maybe[i];
                if f.optional && (!class || f.declared_only) && !added[i] {
                    maybe[i] = true;
                }
                added[i] = true;
                pairs.extend([i as u32, j as u32]);
            }
            if class && !crate::key_order::ordered_classes_in(self).contains(&d) {
                // Its objects list their keys as declared.
                out.extend(pairs.iter().step_by(2));
            } else if !pairs.is_empty() {
                out.extend([PLAN_SOURCE, d.0, NO_LOCAL, 0, pairs.len() as u32 / 2]);
                out.extend(pairs);
            }
        }
        let mut orders = vec![(r, out)];
        if varies {
            orders.push((r, OPTIONAL_WRITE.to_vec()));
        }
        orders
    }
}
