//! The edited functions of a reload as a unit of their own over the kept program
//! (docs/internals/design/dev-warm-front-end.md, "D. Per-function passes"): the kept context,
//! finished as std's unit is (`crate::units`), with the edited functions checked again in place, so
//! that the passes after the bodies go through them alone and read the finished results of every
//! other definition.

use velt_syntax::ast::FnDecl;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnSource};
use crate::hir::DefId;

/// The kept check's finished context `cx` as a finished unit, which nothing writes any more.
pub(crate) fn finish(cx: &mut Ctx) {
    crate::units::finish_std(cx);
    crate::body::lazy_std::adopt_walk(cx);
    cx.body_records = None;
    cx.units = true;
    cx.units_stage = crate::units::Stage::App;
}

/// The bodies of `edited` (each function with its new declaration) checked again in `cx`
/// ([`finish`]), as the unit after it, and the passes after the bodies over them. `before` is the
/// kept check's context from before those passes, whose records the functions start from. `Err`
/// says why the edit concerns more than its functions.
pub(crate) fn check<'m>(
    cx: &mut Ctx<'m>,
    before: &Ctx<'m>,
    edited: &[(DefId, &'m FnDecl)],
) -> Result<(), String> {
    cx.stack_base = crate::stack_address();
    let kept = cx.info.len();
    let was: Vec<_> = (edited.iter()).map(|&(d, _)| interface(cx, d)).collect();
    let from = cx.diags.len();
    crate::timings::pass("unit: bodies", || {
        for &(d, decl) in edited {
            crate::units::glue::edit(cx, d, |cx| {
                if let DefInfo::Fn(f) = &before.info[d.0 as usize] {
                    let mut f = f.clone();
                    f.set_source(Some(FnSource::Decl(decl)));
                    f.state = BodyState::Unchecked;
                    cx.info[d.0 as usize] = DefInfo::Fn(f);
                }
            });
        }
    });
    let mut bodies: Vec<DefId> = edited.iter().map(|e| e.0).collect();
    bodies.extend(cx.unit_glue.iter().copied());
    bodies.extend((kept..cx.info.len()).map(|i| DefId(i as u32)));
    let more = crate::timings::pass("unit: live code", || {
        crate::body::lazy_std::reach_edited(cx, &bodies)
    });
    if more {
        return Err("the edit reaches std code the kept check did not check or load".into());
    }
    crate::body::lazy_std::adopt_walk(cx);
    crate::timings::pass("unit: passes", || crate::analysis::analyze_after_phase(cx));
    if let Some(d) = cx.diags.get(from) {
        return Err(format!("it reports something: {}", d.message));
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
    Ok(())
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
