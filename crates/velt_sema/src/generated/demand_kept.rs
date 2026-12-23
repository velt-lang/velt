//! What std's unit keeps for [`super::may_reach`] (#2943): of the calls in std's code, those that
//! can lead to an instance of a generated function. A check by units reads none of std's bodies
//! for them, which would decode each one the program has.
//!
//! [`calls_in`] and [`field_calls_in`] find the calls, both when the unit is made and in a check
//! that reads a body, so what is kept is what reading it would find; with
//! `VELT_UNITS_WALK_CHECK=1` a check reads the bodies too and compares.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId};
use crate::types::collect_params;

/// A call in the body of the first, or a function value made there, of the second at these type
/// arguments.
pub(crate) type Call = (DefId, DefId, Vec<TyId>);

fn callee(e: &Expr) -> Option<(DefId, &[TyId])> {
    match &e.kind {
        E::Call {
            callee: Callee::Def(d, args),
            ..
        }
        | E::FnRef(d, args) => Some((*d, args.as_slice())),
        _ => None,
    }
}

/// The calls in `d`'s code: a function's body, a module constant's initializer. Whether it
/// has any (yet).
pub(super) fn calls_in(cx: &Ctx, d: DefId, look: &mut dyn FnMut(DefId, &[TyId])) -> bool {
    let i = d.0 as usize;
    let mut each = |e: &Expr| {
        if let Some((callee, args)) = callee(e) {
            look(callee, args);
        }
    };
    if let Some(Def::Fn(f)) = cx.defs.get(i).and_then(|f| f.as_ref()) {
        crate::visit_ref::exprs(&f.body.block, &mut each);
        return true;
    }
    let DefInfo::Global(g) = &cx.info[i] else {
        return false;
    };
    let Some(init) = &g.init else {
        return false;
    };
    crate::visit_ref::exprs_in(init, &mut each);
    true
}

/// The functions the defaults of the fields of class `d` call.
pub(super) fn field_calls_in(cx: &Ctx, d: DefId, look: &mut dyn FnMut(DefId)) {
    let DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
        return;
    };
    let own = a.fields[a.own_fields_start..].iter();
    let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
    for e in own.filter_map(|x| x.default.as_ref()).chain(redefined) {
        crate::visit_ref::exprs_in(e, &mut |e| {
            if let Some((d, _)) = callee(e) {
                look(d);
            }
        });
    }
}

/// As std's stage ends: its generated functions, the calls that can lead to an instance of one,
/// and the calls in fields' defaults of the functions these calls name.
///
/// A call can when it names a generated function, or a function with such a call that passes a
/// type parameter on. [`super::may_reach`] follows a call for the same reasons, by the parameter:
/// it follows no call left out here.
pub(crate) fn keep(cx: &mut Ctx) {
    let all = || (0..cx.info.len() as u32).map(DefId);
    let generated: Vec<DefId> = all().filter(|d| cx.generator_of(*d).is_some()).collect();
    let mut calls: Vec<Call> = vec![];
    let mut fields: Vec<(DefId, DefId)> = vec![];
    for d in all() {
        _ = calls_in(cx, d, &mut |callee, args| {
            calls.push((d, callee, args.to_vec()));
        });
        field_calls_in(cx, d, &mut |callee| fields.push((d, callee)));
    }
    let mut leads: FxHashSet<DefId> = generated.iter().copied().collect();
    let passes_on = |args: &[TyId]| {
        let mut params = vec![];
        (args.iter()).for_each(|t| collect_params(&cx.ty, *t, &mut params));
        args.is_empty() || !params.is_empty()
    };
    loop {
        let before = leads.len();
        for (caller, callee, args) in &calls {
            if leads.contains(callee) && !leads.contains(caller) && passes_on(args) {
                leads.insert(*caller);
            }
        }
        if leads.len() == before {
            break;
        }
    }
    calls.retain(|(_, callee, _)| leads.contains(callee));
    fields.retain(|(_, callee)| leads.contains(callee));
    cx.unit_sums.generated_fns = generated;
    cx.unit_sums.leading_calls = calls;
    cx.unit_sums.leading_field_calls = fields;
}

/// What std's unit keeps, as a check by units looks for it.
pub(super) struct Kept<'a> {
    calls: &'a [Call],
    fields: &'a [(DefId, DefId)],
    /// With `VELT_UNITS_WALK_CHECK`: the functions whose calls are kept.
    compare: Option<FxHashSet<DefId>>,
}

impl<'a> Kept<'a> {
    pub(super) fn of(cx: &'a Ctx, generated: &FxHashSet<DefId>) -> Self {
        let calls = &cx.unit_sums.leading_calls[..];
        let names = || {
            let named = calls.iter().map(|(_, callee, _)| *callee);
            named.chain(generated.iter().copied()).collect()
        };
        Kept {
            calls,
            fields: &cx.unit_sums.leading_field_calls,
            compare: crate::body::lazy_std::walk_check().then(names),
        }
    }

    /// The calls kept of `d`: `None` when its code is not the unit's, or no longer.
    pub(super) fn calls(&self, cx: &Ctx, d: DefId) -> Option<&'a [Call]> {
        let i = d.0 as usize;
        if d.0 >= cx.unit_base || !cx.defs.is_frozen(i) || !cx.info.is_frozen(i) {
            return None;
        }
        let kept = of(self.calls, d, |c| c.0);
        if let Some(names) = &self.compare {
            let mut found: Vec<Call> = vec![];
            calls_in(cx, d, &mut |callee, args| {
                if names.contains(&callee) {
                    found.push((d, callee, args.to_vec()));
                }
            });
            assert!(found == kept, "{}{kept:?}\n{found:?}", differ(d));
        }
        Some(kept)
    }

    /// The calls kept of the defaults of `d`'s fields, as [`Kept::calls`].
    pub(super) fn field_calls(&self, cx: &Ctx, d: DefId) -> Option<&'a [(DefId, DefId)]> {
        if d.0 >= cx.unit_base || !cx.info.is_frozen(d.0 as usize) {
            return None;
        }
        let kept = of(self.fields, d, |c| c.0);
        if let Some(names) = &self.compare {
            let mut found = vec![];
            field_calls_in(cx, d, &mut |callee| {
                if names.contains(&callee) {
                    found.push((d, callee));
                }
            });
            assert!(found == kept, "{}{kept:?}\n{found:?}", differ(d));
        }
        Some(kept)
    }
}

/// The entries of `all`, which are in the order of their definitions, that are `d`'s.
fn of<T>(all: &[T], d: DefId, def: impl Fn(&T) -> DefId) -> &[T] {
    let from = all.partition_point(|c| def(c).0 < d.0);
    let to = from + all[from..].partition_point(|c| def(c).0 == d.0);
    &all[from..to]
}

fn differ(d: DefId) -> String {
    format!(
        "ICE: the calls kept of std's definition {} are not its code's:\n",
        d.0
    )
}
