//! The edited functions of a reload as a unit of their own over the kept program
//! (docs/internals/design/dev-warm-front-end.md, "D. Per-function passes"): the kept context,
//! finished as std's unit is (`crate::units`), with the edited functions checked again in place, so
//! that the passes after the bodies go through them alone and read the finished results of every
//! other definition.

mod facts;

use velt_syntax::ast::FnDecl;

use crate::body::recheck::Bodies;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnSource};
use crate::hir::{Def, DefId, Program};

/// The kept check's context (`cx`, and `done` with its `program` as it was finished) with the edited
/// functions checked again alone: the program after the edit and its diagnostics, or why the edit
/// concerns more. `swap` gives the context the edited modules.
pub(crate) fn reload(
    (cx, done, program): (&Ctx<'static>, &Ctx<'static>, &Program),
    before: &Ctx<'static>,
    edited: &[(DefId, &'static FnDecl)],
    swap: impl FnOnce(&mut Ctx<'static>),
) -> Result<(Program, velt_common::Diagnostics), String> {
    let mut unit = crate::timings::pass("unit: copy", || cx.clone());
    crate::timings::pass("unit: finish", || finish(&mut unit, done));
    swap(&mut unit);
    let was = check(&mut unit, before, edited)?;
    let out = crate::timings::pass("unit: replace", || replace(&mut unit, done, program, &was))?;
    Ok((out, std::mem::take(&mut unit.diags)))
}

/// The kept check's context `cx` as a finished unit, which nothing writes any more, with the types
/// and definitions its program got as it was finished (`done`): a type or definition an edit
/// makes comes after them.
pub(crate) fn finish<'m>(cx: &mut Ctx<'m>, done: &Ctx<'m>) {
    cx.ty = done.ty.clone();
    for i in cx.info.len()..done.info.len() {
        cx.info.push(done.info[i].clone());
        cx.def_spans.push(done.def_spans[i]);
        cx.defs.push(done.defs[i].clone());
    }
    crate::units::finish_std(cx);
    crate::body::lazy_std::adopt_walk(cx);
    cx.body_records = None;
    cx.units = true;
    cx.units_stage = crate::units::Stage::App;
}

/// What an edit leaves of the bodies as they were.
pub(crate) struct Was {
    bodies: Bodies,
    /// The closures the new bodies have no longer.
    closures: Vec<DefId>,
}

/// The bodies of `edited` (each function with its new declaration) checked again in `cx`
/// ([`finish`]), as the unit after it, and the passes after the bodies over them. `before` is the
/// kept check's context from before those passes, whose records the functions start from. `Err`
/// says why the edit concerns more than its functions; `Ok` gives what is gone.
pub(crate) fn check<'m>(
    cx: &mut Ctx<'m>,
    before: &Ctx<'m>,
    edited: &[(DefId, &'m FnDecl)],
) -> Result<Was, String> {
    cx.stack_base = crate::stack_address();
    let kept = cx.info.len();
    let was: Vec<_> = (edited.iter()).map(|&(d, _)| interface(cx, d)).collect();
    // What the bodies reported as they were goes with them.
    let ids: Vec<DefId> = edited.iter().map(|e| e.0).collect();
    let bodies = Bodies::of(before, &ids);
    // Its functions carry the place of its first use, which moves with the edit.
    let methods = (cx.iface_adapters.values())
        .flat_map(|a| cx.impls[a.impl_index as usize].methods.iter())
        .filter_map(|&m| before.try_fn(m));
    if methods.into_iter().any(|f| bodies.holds(&f.span)) {
        return Err(
            "the function is the first to need an interface at other type arguments".into(),
        );
    }
    cx.diags.retain(|d| {
        let at = d.labels.first().map(|l| l.span);
        !at.is_some_and(|s| bodies.holds(&s))
    });
    facts::forget_answers(cx);
    crate::body::recheck::forget_places(cx, &bodies);
    let inside = |s: &velt_common::Span| bodies.holds(s);
    cx.arrow_defaults.retain(|(s, ..)| !inside(s));
    cx.literal_orders.retain(|(s, _)| !inside(s));
    (edited.iter()).for_each(|&(d, _)| crate::body::recheck::forget_notes(cx, d));
    // Walked from the functions as they were: a walk begun at some functions finds a little more
    // than the kept one did from the program's roots, which is not the edit's doing.
    crate::timings::pass("unit: live code before", || {
        crate::body::lazy_std::reach_edited(cx, &ids)
    });
    let orders = cx.key_orders.len();
    let from = cx.diags.len();
    let mut closures = vec![];
    let values: Vec<DefId> = cx.generator_values.values().map(|v| v.0).collect();
    crate::timings::pass("unit: bodies", || {
        for &(d, decl) in edited {
            let gone = crate::units::glue::edit(cx, d, |cx| {
                if let DefInfo::Fn(f) = &before.info[d.0 as usize] {
                    let mut f = f.clone();
                    f.set_source(Some(FnSource::Decl(decl)));
                    f.state = BodyState::Unchecked;
                    cx.info[d.0 as usize] = DefInfo::Fn(f);
                }
            });
            closures.extend(gone);
        }
    });
    if closures.iter().any(|c| values.contains(c)) {
        return Err("the edit names a generator no longer whose value others read".into());
    }
    let glue = &cx.unit_glue;
    (cx.closure_changes).retain(|d, _| !glue.contains(d) && !closures.contains(d));
    let mut unit: Vec<DefId> = edited.iter().map(|e| e.0).collect();
    unit.extend(cx.unit_glue.iter().copied());
    unit.extend((kept..cx.info.len()).map(|i| DefId(i as u32)));
    let more = crate::timings::pass("unit: live code", || {
        crate::body::lazy_std::reach_edited(cx, &unit)
    });
    if more {
        return Err("the edit reaches std code the kept check did not check or load".into());
    }
    crate::body::lazy_std::adopt_walk(cx);
    crate::timings::pass("unit: passes", || crate::analysis::analyze_after_phase(cx));
    if let Some(d) = cx.diags.get(from) {
        return Err(format!("it reports something: {}", d.message));
    }
    if cx.key_orders.len() > orders {
        return Err("the edit adds a key order".into());
    }
    if let Some(what) = raised(cx, kept) {
        return Err(format!("the edit changes {what} of other definitions"));
    }
    for (&(d, _), was) in edited.iter().zip(was) {
        if interface(cx, d) != was {
            return Err(format!(
                "the edit changes what callers see of `{}`",
                cx.fn_info(d).name
            ));
        }
    }
    Ok(Was { bodies, closures })
}

/// What other definitions' passes read of function `d`: its signature as the passes finished it.
fn interface(cx: &Ctx, d: DefId) -> String {
    let f = cx.fn_info(d);
    let params: Vec<_> = f.params.iter().map(|p| (p.ty, p.mode)).collect();
    let this = f.this.as_ref().map(|t| t.mode);
    format!(
        "{params:?} {this:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        f.ret,
        f.throws,
        f.soft_params,
        f.modified_params,
        f.written_params,
        f.lent_fn_params,
        f.inherits_this
    )
}

/// What the passes would write of a definition of the kept program, if anything.
fn raised(cx: &Ctx, kept: usize) -> Option<&'static str> {
    let r = &cx.unit_sums.raised;
    let of_kept = |d: &DefId| (d.0 as usize) < kept && !cx.unit_glue.contains(d);
    if r.fns.keys().any(of_kept) || !r.slots.is_empty() || r.demoted.keys().any(of_kept) {
        return Some("the parameter modes");
    }
    if r.throws.keys().any(of_kept) {
        return Some("the errors");
    }
    (!r.vtables.is_empty() || !r.added.is_empty() || !r.added_fills.is_empty())
        .then_some("the method tables")
}

/// The kept `program` with the functions checked again in `cx` ([`check`]) in place of theirs,
/// finished as `crate::program` finished the rest from `done`. `Err` says what of the program the
/// edit adds to or changes besides.
pub(crate) fn replace(
    cx: &mut Ctx,
    done: &Ctx,
    program: &Program,
    was: &Was,
) -> Result<Program, String> {
    let kept = program.defs.len();
    if !done.object_impls.widen.widened.is_empty()
        || done.objects.layouts.families.values().any(|f| f.used)
    {
        return Err("the program widens object layouts".into());
    }
    // Their text is in the bodies that ask for it, printed when the whole program is finished.
    if !cx.gpu.marked.is_empty() {
        return Err("the program has code for the graphics card".into());
    }
    // The variables of the error sets are what they were, and erased types have their solutions.
    let solved = |(t, s): (&crate::hir::TyId, &crate::hir::TyId)| {
        done.fn_sites.solved.get(t).is_none_or(|was| was == s)
    };
    if !cx.fn_sites.solved.iter().all(solved) {
        return Err("the edit changes the solution of an error set".into());
    }
    let new = done.ty.table.len() as u32..cx.ty.table.len() as u32;
    if !done.fn_sites.vars.is_empty() && (new.map(crate::hir::TyId)).any(|t| cx.mentions_err_var(t))
    {
        return Err("the edit makes a type of an error set that is solved".into());
    }
    if let Some(what) = facts::grown(cx, done) {
        return Err(format!("the edit changes {what}"));
    }
    let mut ids: Vec<usize> = cx.unit_glue.iter().map(|d| d.0 as usize).collect();
    ids.extend(was.closures.iter().map(|d| d.0 as usize));
    ids.extend(kept..cx.info.len());
    ids.sort_unstable();
    if (ids.iter()).any(|&i| !matches!(cx.info[i], DefInfo::Fn(_))) {
        return Err("the edit makes a type".into());
    }
    cx.thaw_defs();
    crate::union_views::finish_in(cx, Some(ids.clone()));
    cx.erasure = done.erasure.clone();
    let mut out = program.clone();
    for i in ids {
        crate::finalize::finish_fn(cx, i);
        let Some(Def::Fn(mut f)) = cx.defs[i].clone() else {
            return Err("a function the edit left without a body".into());
        };
        cx.erase_fn(&mut f);
        match i < kept {
            true => out.defs[i] = Def::Fn(f),
            false => out.defs.push(Def::Fn(f)),
        }
    }
    facts::adopt(cx, &mut out, &was.bodies, &was.closures);
    out.types = cx.ty.table.clone();
    Ok(out)
}
