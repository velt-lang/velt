//! What std's unit keeps for [`super::compute`] where it walks everything: a method a dynamic
//! call may run, a closure or a constructor leads to a generated function. Most of the unit's
//! definitions add nothing even then, and reading one decodes it, so a check by units reads those
//! that may ([`Kept::adding`]) of the ones the program has.
//!
//! One adds something when it names a generated function, or one that hands its needs on: a call, a
//! closure it makes, what it constructs, or a method of a class it mentions, which a dynamic call
//! may run. The type arguments are not looked at, so what is kept is at least what adds. With
//! `VELT_UNITS_KEPT_CHECK=1` a check reads all of them too and compares.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::body::lazy_std;
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::dispatch::Dispatch;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::inst_sites::{collect_from, collect_of, Uses};
use crate::units::Stage;

/// A generic interface method called at concrete type arguments: its name and these.
pub(super) type MethodArgs = (String, Vec<TyId>);

/// What a finished unit keeps (`units::Summaries`).
#[derive(Clone, Default)]
pub(crate) struct Kept {
    /// The definitions that may add to the demand, sorted.
    adding: Vec<DefId>,
    /// The calls of generic interface methods in its code, in the order of their callers.
    method_args: Vec<(DefId, String, Vec<TyId>)>,
}

/// As std's stage ends: what the app's stage asks of its definitions.
pub(crate) fn keep(cx: &mut Ctx) {
    let mut uses = collect_from(cx, false, 0, true);
    let mut dispatch = Dispatch::default();
    for (_, u) in &mut uses {
        u.dispatch(cx, &mut dispatch);
    }
    let generated = cx.unit_sums.generated_fns.clone();
    let adding = adding(&uses, generated, |d| hands_on(cx, d));
    let mut method_args = vec![];
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        let of_d = method_args_in(cx, d).into_iter();
        method_args.extend(of_d.map(|(name, targs)| (d, name, targs)));
    }
    cx.unit_sums.demand = Kept {
        adding,
        method_args,
    };
}

/// The definitions of `uses` that name one of the `generated` functions, or one of these that
/// `hands_on` what it needs; sorted.
fn adding(
    uses: &[(DefId, Uses)],
    generated: Vec<DefId>,
    hands_on: impl Fn(DefId) -> bool,
) -> Vec<DefId> {
    let mut readers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (d, u) in uses {
        u.reads()
            .for_each(|r| readers.entry(r).or_default().push(*d));
    }
    let mut adding: FxHashSet<DefId> = FxHashSet::default();
    let mut work = generated;
    while let Some(d) = work.pop() {
        for &r in readers.get(&d).into_iter().flatten() {
            if adding.insert(r) && hands_on(r) {
                work.push(r);
            }
        }
    }
    let mut adding: Vec<DefId> = adding.into_iter().collect();
    adding.sort_unstable();
    adding
}

/// May `d` need an instance at type parameters of its own, which those that run it give?
fn hands_on(cx: &Ctx, d: DefId) -> bool {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => {
            !f.generics.names.is_empty() || matches!(f.kind, FnKind::Closure | FnKind::IfaceDefault)
        }
        DefInfo::Adt(a) => !a.generics.names.is_empty(),
        _ => false,
    }
}

/// Is `d` as the unit has it?
fn of_unit(cx: &Ctx, d: DefId) -> bool {
    let i = d.0 as usize;
    cx.units_stage == Stage::App
        && d.0 < cx.unit_base
        && cx.defs.is_frozen(i)
        && cx.info.is_frozen(i)
}

/// Does the program give a class of the unit a method that hands on a need? Code of the unit that
/// mentions the class may run it then.
fn gives_methods(cx: &Ctx) -> bool {
    let own = cx.impls.iter().skip(cx.unit_sums.impls as usize);
    let of_unit = |t: TyId| matches!(cx.ty.kind(t), TyKind::Adt(d, _) if d.0 < cx.unit_base);
    let mut methods = own.filter(|i| of_unit(i.ty)).flat_map(|i| &i.methods);
    methods.any(|m| match m.0 < cx.unit_base {
        true => cx.unit_sums.demand.adding.binary_search(m).is_ok(),
        false => hands_on(cx, *m),
    })
}

/// The [`Uses`] of the definitions from `from` on that the program has, without those of the unit
/// that add nothing; of all of them where `every`.
pub(super) fn uses_from(cx: &mut Ctx, from: usize, types: bool, every: bool) -> Vec<(DefId, Uses)> {
    if cx.units_stage != Stage::App || every || gives_methods(cx) {
        return collect_from(cx, false, from, types);
    }
    lazy_std::prepare_walk(cx);
    let wanted = (from..cx.info.len()).map(|i| DefId(i as u32));
    let wanted = wanted.filter(|&d| adds(cx, d) && lazy_std::walks(cx, d));
    let wanted = wanted.collect();
    collect_of(cx, types, &wanted)
}

/// May `d` add to the demand? Of a definition that is not the unit's, or no longer, not known.
pub(super) fn adds(cx: &Ctx, d: DefId) -> bool {
    !of_unit(cx, d) || cx.unit_sums.demand.adding.binary_search(&d).is_ok()
}

/// The concrete type arguments of the generic interface methods the program calls through an
/// interface value or a bounded type parameter (`Callee::Dyn`, `Callee::ParamMethod`), by the
/// method's name: those of the definitions from `from` on, and of the unit's.
pub(super) fn method_args(cx: &mut Ctx, from: usize) -> Vec<MethodArgs> {
    lazy_std::prepare_walk(cx);
    let kept = &cx.unit_sums.demand.method_args;
    let kept = kept
        .iter()
        .filter(|(d, ..)| of_unit(cx, *d) && lazy_std::walks(cx, *d));
    let mut out: Vec<MethodArgs> = kept
        .map(|(_, n, targs)| (n.clone(), targs.clone()))
        .collect();
    for i in from..cx.defs.len() {
        let d = DefId(i as u32);
        if !of_unit(cx, d) && lazy_std::walks(cx, d) {
            out.extend(method_args_in(cx, d));
        }
    }
    let mut seen = FxHashSet::default();
    out.retain(|m| seen.insert(m.clone()));
    out
}

/// Those in the body of `d`.
fn method_args_in(cx: &Ctx, d: DefId) -> Vec<MethodArgs> {
    args_in(cx, d, false)
}

/// The calls of generic interface methods in the body of generic function `d` at type arguments
/// that name its type parameters (`open`), or the others.
pub(super) fn args_in(cx: &Ctx, d: DefId, open: bool) -> Vec<MethodArgs> {
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return vec![];
    };
    let mut out = vec![];
    crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let (iface, slot, targs) = match callee {
            Callee::Dyn {
                slot,
                method_type_args,
            } => match args.first().map(|a| cx.ty.kind(a.ty)) {
                Some(TyKind::Dyn(iface, _)) => (*iface, *slot, method_type_args),
                _ => return,
            },
            Callee::ParamMethod {
                iface,
                slot,
                method_type_args,
                ..
            } => (*iface, *slot, method_type_args),
            _ => return,
        };
        if targs.is_empty() || targs.iter().any(|t| cx.ty.mentions_param(*t)) != open {
            return;
        }
        let of_iface = cx.iface(iface).and_then(|i| i.methods.get(slot as usize));
        out.extend(of_iface.map(|m| (m.name.clone(), targs.to_vec())));
    });
    out
}

/// In the app's stage of a check by units: the instances the program reaches, with those of the calls of std's
/// that only code not reached so far makes ([`super::record_unreached`]). Some of it is reached after the generated
/// phase: the program's module state is told then, and with it a constant no code reads, whose value is made
/// all the same (`lazy_std`'s `slots_told`). What it needs is asked for as the check ends, and the next check
/// is given the code in this phase, where nothing asks for it yet.
pub(crate) fn late(cx: &mut Ctx) -> Vec<super::Instance> {
    if cx.units_stage != Stage::App {
        return vec![];
    }
    let mut walked = super::Walked {
        late: true,
        ..super::Walked::default()
    };
    let mut found = super::compute_with(cx, &mut walked);
    let mut clean = FxHashSet::default();
    found.retain(|(_, targs, _)| !super::reaches_error(cx, targs, &mut clean));
    found
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Kept { adding, method_args, }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::Span;

    const AT: Span = Span::DUMMY;

    fn calls(d: u32) -> Uses {
        Uses::for_test(vec![(DefId(d), vec![], AT)], vec![])
    }

    /// What leads to generated function 0 by each way there is; those from 20 on have no type
    /// parameters.
    #[test]
    fn what_leads_to_a_generated_function_adds() {
        let closure = Uses::for_test(vec![], vec![DefId(2)]);
        let mut mentions = Uses::default();
        mentions.dyn_calls.push((DefId(3), vec![], AT));
        let uses = [
            (DefId(1), calls(0)),
            (DefId(2), calls(1)),
            // It makes the closure 2.
            (DefId(3), closure),
            // It mentions the class of the method 3.
            (DefId(4), mentions),
            // It knows the types: who calls it adds nothing.
            (DefId(20), calls(4)),
            (DefId(21), calls(20)),
            // It leads nowhere.
            (DefId(22), calls(23)),
        ];
        let found = adding(&uses, vec![DefId(0)], |d| d.0 < 10);
        assert_eq!(found, [1, 2, 3, 4, 20].map(DefId));
    }
}
