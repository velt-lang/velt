//! The edited functions of a reload as a unit of their own over the kept program
//! (docs/internals/design/dev-warm-front-end.md, "D. Per-function passes"): the kept context,
//! finished as std's unit is, with the edited functions added past its end, so that the passes
//! after the bodies go through them alone.

use velt_syntax::ast::FnDecl;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnSource};
use crate::hir::DefId;

/// The passes over `edited` (a function with its new declaration), as a unit past the end of `cx`,
/// a kept check's finished context; `before` is its context from before the passes. Times each step.
pub(crate) fn try_unit<'m>(
    mut cx: Ctx<'m>,
    before: &Ctx<'m>,
    edited: &[(DefId, &'m FnDecl)],
) -> Result<(), String> {
    cx.stack_base = crate::stack_address();
    cx.body_records = None;
    crate::timings::pass("unit: finish", || {
        crate::units::finish_std(&mut cx);
        cx.units = true;
        cx.units_stage = crate::units::Stage::App;
    });
    let from = cx.diags.len();
    let mut added = vec![];
    crate::timings::pass("unit: check bodies", || {
        for &(old, decl) in edited {
            let DefInfo::Fn(f) = &before.info[old.0 as usize] else {
                continue;
            };
            let mut f = f.clone();
            f.set_source(Some(FnSource::Decl(decl)));
            f.state = BodyState::Unchecked;
            cx.closure_counts.remove(&f.name);
            let d = cx.alloc_def(before.def_spans[old.0 as usize], DefInfo::Fn(f));
            added.push(d);
        }
        for &d in &added {
            crate::body::ensure_body(&mut cx, d);
        }
    });
    for d in cx.diags.iter().skip(from) {
        eprintln!("unit: after the bodies: {}", d.message);
    }
    let from = cx.diags.len();
    crate::timings::pass("unit: passes", || {
        crate::analysis::analyze_after_phase(&mut cx)
    });
    for d in cx.diags.iter().skip(from) {
        eprintln!("unit: after the passes: {}", d.message);
    }
    let r = &cx.unit_sums.raised;
    eprintln!(
        "unit: {} definitions added; raised of the kept ones: {} modes, {} slots, {} throws, {} demoted",
        cx.defs.len() - cx.unit_base as usize,
        r.fns.len(),
        r.slots.len(),
        r.throws.len(),
        r.demoted.len()
    );
    Ok(())
}
