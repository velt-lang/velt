//! Which writes through `any` may add a key to an object ([`added_keys`]): the flow asked only what
//! each dynamic value may have been made of ([`super::edges`] with `origins`). A view of an object
//! can't take a key its type lacks (#5791), so a value that may be written such a one stays a copy
//! (`Ctx::given_pairs`).

use rustc_hash::{FxHashMap, FxHashSet};

use super::edges::{self, Edges};
use super::{count, std_files, Place};
use crate::body::lazy_std::record_args;
use crate::ctx::Ctx;
use crate::defs::{is_setter_key, key_member_name, FieldInfo, MethodRef};
use crate::hir::{AdtKind, Callee, Expr, ExprKind as E, TyId, TyKind};
use crate::object_copies::Write;

/// The names of those of `writes`, all through `any`, that may add a key to an object. One doesn't
/// where every value it may write to was made dynamic from a type that declares the name
/// (`const s: any = new S(); s.held = o`), from an array, or from a record. `records`: a record may
/// be a view of an object.
pub(crate) fn added_keys(cx: &Ctx, writes: &[&Write], records: bool) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let none = (FxHashSet::default(), vec![]);
    let flow = edges::flow(cx, &std_files(cx), none, &[], true);
    let mut from: FxHashMap<Place, Vec<Place>> = FxHashMap::default();
    for (&p, to) in &flow.to {
        for &q in to {
            from.entry(q).or_default().push(p);
        }
    }
    let declared = |w: &Write| {
        let Some(mut work) = flow.receivers(w.span) else {
            return false;
        };
        let mut seen = FxHashSet::default();
        while let Some(p) = work.pop() {
            count(1);
            if !seen.insert(p) {
                continue;
            }
            match (p, from.get(&p)) {
                (Place::Made(t), _) if declares(cx, t, &w.name) => {}
                (Place::Made(t), _) if matches!(cx.ty.kind(t), TyKind::Array(_)) => {}
                (Place::Made(t), _) if !records && record_args(cx, t).is_some() => {}
                (Place::Made(_) | Place::Heap, _) => return false,
                (_, None) if flow.params.contains(&p) => {}
                (_, None) => return false,
                (_, Some(before)) => work.extend(before),
            }
        }
        true
    };
    for w in writes {
        if !out.contains(&w.name) && !declared(w) {
            out.push(w.name.clone());
        }
    }
    out
}

/// Has every object of type `t`, a class or an object type, a field or a setter `name`? Not an
/// optional field of an object type: the object may be a view of one without it.
fn declares(cx: &Ctx, t: TyId, name: &str) -> bool {
    let mut at = Some(t);
    while let Some(TyKind::Adt(d, _)) = at.map(|t| cx.ty.kind(t)) {
        let Some(a) = cx.adt(*d) else {
            return false;
        };
        let sets = |(key, m): (&String, &MethodRef)| {
            !m.is_static && is_setter_key(key) && key_member_name(key) == name
        };
        let class = a.kind == AdtKind::Class;
        let has = |f: &FieldInfo| f.name == name && (class || !f.optional);
        if a.fields.iter().any(has) || a.methods.iter().any(sets) {
            return true;
        }
        at = a.base;
    }
    false
}

impl Edges<'_, '_> {
    /// Where the dynamic value `e` may come from, or the types it may have been made of; the heap
    /// for all that isn't followed, and for what isn't dynamic.
    pub(super) fn origin(&self, e: &Expr, out: &mut Vec<Place>) {
        if self.cx.dynamic(self.core(e.ty)).is_none() {
            return out.push(Place::Heap);
        }
        match &e.kind {
            E::Local(l, _) => out.push(Place::Local(self.f, *l)),
            E::Global(d) => out.push(Place::Global(*d)),
            E::ToDyn { expr: x, .. } => match self.cx.dynamic(self.core(x.ty)) {
                Some(_) => self.origin(x, out),
                None => out.push(Place::Made(self.core(x.ty))),
            },
            E::Call { callee, args } => match callee {
                Callee::Def(d, _) if self.fns.contains_key(d) => {
                    out.push(Place::Ret(self.called(e, *d, args)))
                }
                _ => out.push(Place::Heap),
            },
            E::If { then, els, .. } => {
                self.origin(then, out);
                self.origin(els, out);
            }
            E::Logical { lhs, rhs, .. } => {
                self.origin(lhs, out);
                self.origin(rhs, out);
            }
            E::Cast(x) | E::WrapSome(x) | E::UnwrapSome(x, _) => self.origin(x, out),
            _ => out.push(Place::Heap),
        }
    }
}
