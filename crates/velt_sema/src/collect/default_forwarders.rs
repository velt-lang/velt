//! Class methods that forward to the default methods a class takes over from the interfaces it
//! implements: where a class's own method is asked for by its name or slot, not through
//! `lookup_method`, which finds the default itself.

use rustc_hash::FxHashMap;

use super::forwarders::{synth_method, Host, Target};
use super::lookup::{lookup_method, Found};
use crate::ctx::Ctx;
use crate::defs::MethodRef;
use crate::hir::{DefId, TyId};
use crate::hooks;

/// The methods that conversions of a value call by name: text, JSON, numbers and comparisons.
const CONVERSIONS: [&str; 4] = [
    hooks::TO_STRING,
    hooks::TO_JSON,
    "valueOf",
    "[Symbol.toPrimitive]",
];

/// Gives class `d` a method of its own for each method conversions call that it takes over from an
/// interface of the program: `${c}` calls the default `toString()` as `c.toString()` does. Where a
/// base class has one with a slot in `d`'s table (`entries`, `slots`), the class's takes the slot; a
/// default of another signature than that one's leaves the class as it is.
pub(super) fn conversions(
    cx: &mut Ctx,
    d: DefId,
    self_args: &[TyId],
    (entries, slots): (&mut [DefId], &FxHashMap<String, u32>),
) {
    for name in CONVERSIONS {
        let taken = cx.adt(d).is_some_and(|a| {
            !a.methods.contains_key(name)
                && (a.implements.iter()).any(|b| {
                    cx.iface(b.iface).is_some_and(|i| {
                        !cx.scopes[i.module].is_std
                            && (i.methods.iter()).any(|m| m.name == name && m.default.is_some())
                    })
                })
        });
        if !taken {
            continue;
        }
        let slot = slots.get(name).map(|&s| s as usize);
        if slot.is_some() && !same_signature(cx, d, self_args, name) {
            continue;
        }
        let made = default_forwarder(cx, d, self_args, name);
        if let (Some(s), Some(def)) = (slot, made) {
            entries[s] = def;
        }
    }
}

/// Has the default method `name` that class `d` takes over the parameters and the result of its base
/// class's method of that name?
fn same_signature(cx: &mut Ctx, d: DefId, self_args: &[TyId], name: &str) -> bool {
    let Some(base) = cx.adt(d).and_then(|a| a.base) else {
        return false;
    };
    let base = cx.subst(base, self_args);
    let own = lookup_method(cx, d, self_args, name);
    let inherited = (cx.class_of(base)).and_then(|(b, args)| lookup_method(cx, b, &args, name));
    let (Some(own), Some(inherited)) = (own, inherited) else {
        return false;
    };
    signature(cx, &own) == signature(cx, &inherited)
}

/// The parameter types of `m` and its result type.
fn signature(cx: &mut Ctx, m: &Found) -> Vec<TyId> {
    let args = m.owner_args();
    let f = cx.fn_info(m.def());
    let types: Vec<TyId> = (f.params.iter().map(|p| p.ty)).chain([f.ret]).collect();
    types.into_iter().map(|t| cx.subst(t, &args)).collect()
}

/// A class method of `d` forwarding to the interface default `name` it inherits (so the class
/// vtable holds a class method), registered as `d`'s own method.
pub(super) fn default_forwarder(
    cx: &mut Ctx,
    d: DefId,
    self_args: &[TyId],
    name: &str,
) -> Option<DefId> {
    let Some(Found::Default {
        def,
        iface,
        iface_args,
        implementor,
    }) = lookup_method(cx, d, self_args, name)
    else {
        return None;
    };
    let m = cx
        .iface(iface)?
        .methods
        .iter()
        .find(|m| m.name == name)?
        .clone();
    let params = m
        .params
        .iter()
        .map(|p| {
            let mut p = p.clone();
            p.ty = cx.subst(p.ty, &iface_args);
            p
        })
        .collect();
    let ret = cx.subst(m.ret, &iface_args);
    let mut targs = iface_args;
    targs.push(implementor);
    let qual = cx.adt(d)?.qual_name.clone();
    let host = Host::adt(cx, d);
    let mut_this = m.mut_this;
    let fwd = synth_method(
        cx,
        &host,
        implementor,
        format!("{qual}.{name}"),
        params,
        ret,
        mut_this,
        Target::Default(def, targs),
    );
    let r = MethodRef {
        def: fwd,
        is_static: false,
    };
    cx.adt_mut(d).methods.insert(name.to_string(), r);
    Some(fwd)
}
