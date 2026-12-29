//! The hook of an object literal's method using `this` read as a value through `any`
//! (std/lang/this_fn/literal_method.velt `literalMethod`, velt_vir `literal_method.rs`, #4678). It
//! brings in `ThisFn` and what it holds, so it is reached only where such a method can be read as a
//! value: the program's own code puts a value holding such a literal into an `any`
//! ([`note_boxed`]: the literal itself, a value of an interface one implements, or one nested in an
//! element, a field or a type argument), and reads through `any` by a computed key, by a literal
//! key naming one of those methods (`o.m`, `Reflect.get(o, "m")`), or has `Proxy`, whose `get`
//! trap reads a method its call runs. A program that only calls such methods through `any`
//! (`o.m(x)`, the slot passes the object) doesn't load it, unless such a call reads the method first
//! (`crate::read_first`).

use crate::units::asked::Question;
use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

/// Notes the methods using `this` of the object literals that the values of the program's own
/// code put into an `any` (`into_any`, `(value, any)` types) hold ([`literal_this_methods`]).
pub(super) fn note_boxed(cx: &mut Ctx, into_any: &[(TyId, TyId)]) {
    for &(t, to) in into_any {
        if cx.dynamic(to).is_none() || !cx.lazy.literal_boxed_seen.insert(t) {
            continue;
        }
        // A value of a type parameter may be any such literal the program makes ([`generic`]).
        cx.lazy.literal_generic_box |= cx.ty.mentions_param(t);
        let mut names = vec![];
        literal_this_methods(cx, t, &mut FxHashSet::default(), &mut names);
        cx.lazy.literal_this_names.extend(names);
    }
}

/// The program's own code puts a value of a type parameter into an `any`: every object literal
/// type of the program's own with a method using `this`, and every interface such a literal
/// implements, counts as put there. The definitions added since the last call are looked at.
fn generic(cx: &mut Ctx) {
    let mut names = vec![];
    let new: Vec<usize> = match cx.lazy.literal_scan_from {
        0 => cx
            .types_asked(Question::Pass)
            .iter()
            .map(|d| d.0 as usize)
            .collect(),
        from => (from..cx.info.len()).collect(),
    };
    for i in new {
        let t = match &cx.info[i] {
            DefInfo::Adt(a) if cx.modules.get(a.module).is_some_and(|m| !m.is_std) => {
                cx.ty.intern(TyKind::Adt(DefId(i as u32), vec![]))
            }
            _ => continue,
        };
        literal_this_methods(cx, t, &mut FxHashSet::default(), &mut names);
    }
    cx.lazy.literal_scan_from = cx.info.len();
    for &i in &cx.literal_this_ifaces {
        if let Some(info) = cx.iface(i) {
            names.extend(info.methods.iter().map(|m| m.name.clone()));
        }
    }
    cx.lazy.literal_this_names.extend(names);
}

/// Into `out`, the names of the methods using `this` of the object literals a value of type `t`
/// holds, itself or in what an `any` can read from it: an element, a field of the program's own
/// types (std's hold the program's values only through type arguments), a type argument. A value
/// of an interface such a literal implements (`Ctx::literal_this_ifaces`) gives the interface's
/// methods.
fn literal_this_methods(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>, out: &mut Vec<String>) {
    if !seen.insert(t) {
        return;
    }
    let k = cx.ty.kind(t);
    let mut fields = vec![];
    match k {
        TyKind::Dyn(i, _) if cx.literal_this_ifaces.contains(i) => {
            if let Some(info) = cx.iface(*i) {
                out.extend(info.methods.iter().map(|m| m.name.clone()));
            }
        }
        TyKind::Adt(d, _) => {
            if let Some(a) = cx.adt(*d) {
                // A literal's method using `this`: a field and a method of one name (#3773).
                let this_methods = (a.methods.iter())
                    .filter(|(k, m)| !m.is_static && a.fields.iter().any(|f| &f.name == *k));
                out.extend(this_methods.map(|(k, _)| k.clone()));
                if cx.modules.get(a.module).is_some_and(|m| !m.is_std) {
                    fields.extend(a.fields.iter().map(|f| f.ty));
                }
            }
        }
        _ => {}
    }
    for c in crate::types::children(k).into_iter().chain(fields) {
        literal_this_methods(cx, c, seen, out);
    }
}

/// Marks the hook the first time the program can read such a method as a value (module docs):
/// whether it did. Found only after the passes, it is left to the next round (`Assumed::hooks`).
pub(super) fn demand(cx: &mut Ctx) -> bool {
    use velt_common::std_hooks::{hook_index, HOOKS};
    if cx.lazy.literal_method_hook {
        return false;
    }
    if cx.lazy.literal_generic_box {
        generic(cx);
    }
    if !wanted(cx) {
        return false;
    }
    cx.lazy.literal_method_hook = true;
    let index = hook_index::literal_method;
    if cx.lazy.live.finishing {
        cx.lazy.live.late.hooks.push(index);
        return false;
    }
    let h = &HOOKS[index];
    if crate::std_known::unneeded(cx, h) {
        return false;
    }
    cx.demand_std(h.module());
    match cx.std_def(h.qualified()) {
        Some(crate::ctx::Item::Def(d)) => super::live::mark(cx, d),
        _ => false,
    }
}

/// Can the program read a method using `this` of a literal it puts into an `any` as a value?
fn wanted(cx: &mut Ctx) -> bool {
    let names = &cx.lazy.literal_this_names;
    let facts = &cx.method_facts;
    if names.is_empty() {
        return false;
    }
    if cx.prelude_adt("Proxy").is_some()
        || facts.computed_calls()
        || names.iter().any(|n| facts.read_names.contains(n))
    {
        return true;
    }
    let names = names.clone();
    crate::read_first::reads_one(cx, &names)
}
