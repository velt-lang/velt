//! What the generators' model says of a class or object type that its definition does not list as
//! such: a private field of std, `Set`, the getters of an object literal.

use crate::ctx::Ctx;
use crate::defs::MethodRef;
use crate::hir::{DefId, TyId, TyKind};

/// The first private field std type `d` declares (its state: a runtime handle, a collection's
/// storage), if any.
pub(super) fn std_private_field(cx: &Ctx, d: DefId) -> Option<String> {
    let a = cx.adt(d)?;
    (a.fields.iter())
        .find(|f| {
            f.private_to.is_some_and(|o| cx.keeps_handles(o))
                && !cx.plain_private(f.private_to, &f.name)
        })
        .map(|f| f.name.clone())
}

/// Is `d` std's `Set` (velt/collections; a class whose field 0 is the `Map` of its items)?
pub(super) fn is_std_set(cx: &Ctx, d: DefId) -> bool {
    cx.adt(d).is_some_and(|a| {
        cx.scopes[a.module].is_std
            && a.qual_name.ends_with("::Set")
            && a.fields.first().is_some_and(|f| f.name == "items")
    })
}

/// The getters of object literal type `d` (`get k() { … }`, held as a function in field `k`),
/// with what each returns (as `crate::any`'s `literal_accessors` finds them).
pub(super) fn literal_getters(cx: &mut Ctx, d: DefId) -> Vec<(String, TyId)> {
    let Some(a) = cx.adt(d) else {
        return vec![];
    };
    let n = a.generics.names.len() as u32;
    let fields: Vec<(String, TyId)> = a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
    let own: Vec<TyId> = (0..n).map(|k| cx.ty.intern(TyKind::Param(k))).collect();
    let owner = cx.ty.intern(TyKind::Adt(d, own));
    let Some(iface) = cx.impls.iter().find(|i| i.ty == owner).map(|i| i.iface) else {
        return vec![];
    };
    let Some(i) = cx.iface(iface) else {
        return vec![];
    };
    let mut out = vec![];
    for m in i.methods.iter().filter(|m| m.is_getter) {
        let held = fields.iter().find(|(f, _)| *f == m.name).map(|(_, t)| *t);
        if let Some(t) = held {
            if matches!(cx.ty.kind(t), TyKind::FnPtr { .. }) && t != m.ret {
                out.push((m.name.clone(), m.ret));
            }
        }
    }
    out
}

/// Has the class `d`, or a class of the program's it extends, a getter?
pub(super) fn has_getters(cx: &Ctx, d: DefId) -> bool {
    let mut at = Some(d);
    while let Some(d) = at {
        let Some(a) = cx.adt(d).filter(|a| !cx.scopes[a.module].is_std) else {
            return false;
        };
        let getter = |m: &MethodRef| {
            let f = cx.fn_info(m.def);
            f.is_getter && !m.is_static
        };
        if a.methods.values().any(getter) {
            return true;
        }
        at = a.base.and_then(|b| match cx.ty.kind(b) {
            TyKind::Adt(b, _) => Some(*b),
            _ => None,
        });
    }
    false
}
