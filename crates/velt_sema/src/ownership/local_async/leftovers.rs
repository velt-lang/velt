//! What the decision about async closures leaves besides its reports, for a check of both units
//! in one context (`body::lazy_std::std_then_program`, #5128). Its first pass, over all of std,
//! reports what each non-local closure changes and drops those reports. Reporting takes the
//! closure's changes (`mutated_captures`, with `mutated_through` counted into them) and notes
//! each change and capture as reported, so that nothing is reported twice. Left so, the
//! program's pass would find the changes taken and the reports made, and report nothing for a
//! closure of the program that does cross. So they are put back as they were before the first
//! pass.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::DefId;

type Changes = Vec<(String, Span)>;

/// The state [`save`] keeps.
struct Leftovers {
    /// Each function with changes: what it changes itself and through the closures it captured.
    changes: Vec<(DefId, Changes, Changes)>,
    reported_mutations: Changes,
    reported_captures: Changes,
}

/// The reporting state before the first pass.
fn save(cx: &mut Ctx) -> Leftovers {
    let changes = (cx.fn_defs.iter().copied())
        .filter_map(|d| {
            let f = cx.try_fn(d)?;
            let some = !f.mutated_captures.is_empty() || !f.mutated_through.is_empty();
            some.then(|| (d, f.mutated_captures.clone(), f.mutated_through.clone()))
        })
        .collect();
    Leftovers {
        changes,
        reported_mutations: cx.reported_mutations.clone(),
        reported_captures: cx.reported_captures.clone(),
    }
}

/// Put back what [`save`] kept: every function's changes as they were (none for one that had
/// none), and the reports noted before the first pass.
fn restore(cx: &mut Ctx, kept: Leftovers) {
    for d in cx.fn_defs.clone() {
        if cx.try_fn(d).is_some() {
            let f = cx.fn_info_mut(d);
            f.mutated_captures.clear();
            f.mutated_through.clear();
        }
    }
    for (d, own, through) in kept.changes {
        let f = cx.fn_info_mut(d);
        f.mutated_captures = own;
        f.mutated_through = through;
    }
    cx.reported_mutations = kept.reported_mutations;
    cx.reported_captures = kept.reported_captures;
}

/// `f` by `body::lazy_std::std_then_program`, with what its first pass leaves put back.
pub(super) fn std_then_program(cx: &mut Ctx, f: fn(&mut Ctx)) {
    crate::body::lazy_std::std_then_program(cx, f, save, restore);
}
