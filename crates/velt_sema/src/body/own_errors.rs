//! The errors a function or a module constant is checked with, kept with it. It is checked on
//! demand, also while an expression is only looked at for its type (`FnCx::peek_ty`), whose
//! diagnostics are then dropped as the expression is checked again. The function is not: its
//! error would be lost, and the program compiled with it (#5932).

use velt_common::Diagnostic;

use crate::body::recheck::Mark;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::DefId;

/// Function or constant `d` was checked from `mark` on: keeps the errors of that check, but
/// for those of what it checked on demand itself.
pub(super) fn note(cx: &mut Ctx, d: DefId, mark: &Mark) {
    let held = |cx: &Ctx, e: &Diagnostic| {
        (cx.rec.own_errors.iter()).any(|(o, es)| *o != d && es.iter().any(|x| same(x, e)))
    };
    let errors: Vec<Diagnostic> = (mark.own_diags(cx))
        .filter(|e| e.is_error() && !held(cx, e))
        .cloned()
        .collect();
    cx.rec.own_errors.retain(|(o, _)| *o != d);
    if !errors.is_empty() {
        cx.rec.own_errors.push((d, errors));
    }
}

/// The bodies are checked: reports the errors of functions and constants that were dropped on
/// the way when nothing else is reported.
pub(super) fn report_lost(cx: &mut Ctx) {
    let held = std::mem::take(&mut cx.rec.own_errors);
    if held.is_empty() || cx.diags.iter().any(Diagnostic::is_error) {
        return;
    }
    for (d, errors) in held {
        let checked = match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => f.state == BodyState::Done && cx.defs[d.0 as usize].is_some(),
            DefInfo::Global(g) => g.state == BodyState::Done,
            _ => false,
        };
        // A static method's copy reports its errors where it is used (`Ctx::copy_diags`).
        if checked && !cx.static_copy_of.contains_key(&d) {
            for e in errors {
                if !cx.diags.iter().any(|x| same(x, &e)) {
                    cx.diags.push(e);
                }
            }
        }
    }
}

/// Do `a` and `b` say the same at the same place?
fn same(a: &Diagnostic, b: &Diagnostic) -> bool {
    let at = |d: &Diagnostic| d.labels.first().map(|l| l.span);
    at(a) == at(b) && a.message == b.message
}
