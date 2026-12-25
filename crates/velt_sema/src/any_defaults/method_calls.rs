//! The generic methods a call through `any` reaches (`o.use("k", () => 42)` with
//! `use<T>(key: string, make: () => T): T`).
//!
//! Such a method has no table entry of its own, as `T` is nothing at run time.
//! [`generic_entries`] makes one that calls it at `any` for each type parameter of its own, as a
//! generic function held as `any` is instantiated (`FnCx::fn_ref_slots`). Only parameters that
//! take any type: one with a bound (`K extends string`) may use
//! what an `any` doesn't have. The functions among its arguments convert as those of any other
//! call (`crate::body::expr::dynamic_write_views`).

use crate::body::lazy_std::defs_of;
use crate::collect::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::hir::{DefId, PassMode, TyId, TyKind};

/// The program's classes and object types that a call through `any` by name may reach.
fn program_types(cx: &Ctx) -> Vec<DefId> {
    if !cx.any.is_some_and(|a| a.members)
        || cx.method_facts.call_names.is_empty()
        || cx.units_stage == crate::units::Stage::Std
    {
        return vec![];
    }
    (defs_of(cx, crate::units::kind::ADT).into_iter())
        .map(|i| DefId(i as u32))
        .filter(|&d| cx.adt(d).is_some_and(|a| !cx.scopes[a.module].is_std))
        .collect()
}

/// The methods of `d` itself that the program calls through `any` by name.
fn called_methods(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let names = &cx.method_facts.call_names;
    let mut out: Vec<DefId> = (cx.adt(d).into_iter())
        .flat_map(|a| a.methods.iter())
        .filter(|(k, m)| !m.is_static && names.contains(k.as_str()))
        .map(|(_, m)| m.def)
        .collect();
    out.sort_unstable();
    out
}

/// Makes the entries of the generic methods called through `any` (module docs), which
/// `any_defaults::default_entry` puts in the tables (`Ctx::any_generic_entries`).
pub(crate) fn generic_entries(cx: &mut Ctx) {
    let Some(any) = cx.any.map(|a| a.any) else {
        return;
    };
    let any = cx.ty.intern(TyKind::Dyn(any, vec![]));
    let called = called(cx);
    for &(d, m) in &called {
        if let Some(e) = generic_entry(cx, d, m, any) {
            cx.any_generic_entries.insert(m, e);
        }
    }
    cx.for_reload.any_called_methods = called;
}

/// The methods of the program's types that may be called through `any`, by their type.
pub(crate) fn called(cx: &Ctx) -> Vec<(DefId, DefId)> {
    if cx.any.is_none() {
        return vec![];
    }
    (program_types(cx).into_iter())
        .flat_map(|d| called_methods(cx, d).into_iter().map(move |m| (d, m)))
        .collect()
}

fn generic_entry(cx: &mut Ctx, d: DefId, m: DefId, any: TyId) -> Option<DefId> {
    let host = Host::adt(cx, d);
    let outer = host.generics.len();
    let f = cx.fn_info(m);
    let own = f.generics.len().checked_sub(outer).filter(|n| *n > 0)?;
    let free = |i: usize| {
        f.generics.bounds.get(i).is_none_or(Vec::is_empty)
            && f.generics.constraints.get(i).is_none_or(Option::is_none)
    };
    if !(outer..outer + own).all(free) || f.is_generator || f.is_async_gen || f.is_getter {
        return None;
    }
    let this_mode = f.this.as_ref()?.mode;
    let (mut params, ret, rest) = (f.params.clone(), f.ret, f.rest);
    // The promise a function argument returns may reject with anything, which the type as
    // written allows then, as for a method that isn't generic (`FnCx::dynamic_as_fn`).
    let written: Vec<TyId> = params.iter().map(|p| p.ty).collect();
    let is_async = f.is_async;
    for t in written {
        let t = cx.ty.opt_payload(t).unwrap_or(t);
        cx.seed_dynamic_rejection(t);
    }
    let ret = match is_async {
        true => crate::body::returns::async_call_ret(cx, m, ret),
        false => ret,
    };
    let own_args: Vec<TyId> = (0..outer as u32).map(|i| cx.ty.param(i)).collect();
    let self_ty = cx.ty.intern(TyKind::Adt(d, own_args.clone()));
    let mut args = own_args;
    args.resize(outer + own, any);
    for p in &mut params {
        p.ty = cx.subst(p.ty, &args);
        if let Some(e) = &mut p.default {
            crate::visit::map_expr_types(e, &mut |t| cx.subst(t, &args));
        }
    }
    let ret = cx.subst(ret, &args);
    let qual = cx.adt(d).map(|a| a.qual_name.clone()).unwrap_or_default();
    let name = cx.fn_info(m).name.clone();
    let short = name.rsplit('.').next().unwrap_or_default();
    let name = format!("{qual}.<any {short}>");
    let mut_this = this_mode == PassMode::BorrowMut;
    let target = Target::Default(m, args);
    let e = synth_method(cx, &host, self_ty, name, params, ret, mut_this, target);
    cx.fn_info_mut(e).rest = rest;
    Some(e)
}
