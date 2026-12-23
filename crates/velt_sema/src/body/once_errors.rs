//! The errors of what is checked once per program, at its first use: a module constant's (or a
//! static field's) initializer, and the defaults of a class's fields. That use may be in a trial
//! (`FnCx::peek_ty`, the type of `a` in `a[0] ?? d`), which drops what was reported meanwhile
//! as the use is checked again. The definition is not, so its errors would be lost, and the
//! program built with them. Each one's are kept here, and those missing once all bodies are
//! checked are reported then.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::DefId;

/// Module constant or static field `d`, whose check reported the diagnostics from `from` on, is
/// checked.
pub(super) fn global_done(cx: &mut Ctx, d: DefId, from: usize) {
    cx.rec.globals_done.push(d);
    let Some(g) = cx.global(d) else { return };
    let spans = [
        Some(g.src.span),
        g.src.ann.map(|t| t.span),
        g.src.init.map(|e| e.span),
    ];
    let spans: Vec<Span> = spans.into_iter().flatten().collect();
    keep(cx, d, from, &spans);
}

/// Check the own field defaults of type `d` (once), recording what each may throw.
pub(crate) fn field_defaults(cx: &mut Ctx, d: DefId) {
    let from = cx.diags.len();
    super::field_inits::check_field_defaults(cx, d);
    if cx.diags.len() <= from {
        return;
    }
    let decl = cx.adt(d).and_then(|a| a.decl.get());
    let defaults = decl.into_iter().flat_map(|c| &c.fields);
    let spans: Vec<Span> = (defaults.filter_map(|f| f.default.as_ref()))
        .map(|e| e.span)
        .collect();
    keep(cx, d, from, &spans);
}

/// Keeps the diagnostics from `from` on that are about a place in `spans`: the others belong to
/// what `d` uses, which reports its own.
fn keep(cx: &mut Ctx, d: DefId, from: usize, spans: &[Span]) {
    let inside = |s: Span| (spans.iter()).any(|o| o.file == s.file && o.lo <= s.lo && s.hi <= o.hi);
    let own: Vec<Diagnostic> = (cx.diags.iter().skip(from))
        .filter(|x| x.labels.first().is_some_and(|l| inside(l.span)))
        .cloned()
        .collect();
    match own.is_empty() {
        true => drop(cx.once_diags.remove(&d)),
        false => drop(cx.once_diags.insert(d, own)),
    }
}

/// Reports what is kept and was dropped since, once all bodies are checked.
pub(super) fn report_dropped(cx: &mut Ctx) {
    let mut kept: Vec<(DefId, Vec<Diagnostic>)> =
        std::mem::take(&mut cx.once_diags).into_iter().collect();
    kept.sort_by_key(|(d, _)| d.0);
    for (d, own) in kept {
        // Unchecked again since: not used after the trial that read it was undone.
        if matches!(&cx.info[d.0 as usize], DefInfo::Global(g) if g.state != BodyState::Done) {
            continue;
        }
        for x in own {
            let at = |d: &Diagnostic| d.labels.first().map(|l| l.span);
            if !(cx.diags.iter()).any(|y| y.message == x.message && at(y) == at(&x)) {
                cx.diags.push(x);
            }
        }
    }
}
