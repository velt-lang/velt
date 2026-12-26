//! The bodies of a kept check (`crate::kept`) checked again after an edit, and the passes after them.

use velt_common::Span;

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::kept_reload::{same_signature, signature};
use crate::SourceModule;

/// Gives `cx` the edited `modules` in place of its own, whose edited code was at the first of
/// `places` and is at the second. Not when the edit changes which array literals hold any value.
/// What a body's check reads of its module (the names its function literals take,
/// `ast::Module::fn_names`) is the new text's from here on. Its other definitions keep their old
/// declarations, which are where the new ones are (`others_stay`) and only their bodies set apart
/// from them.
///
/// # Safety
/// `cx` may not read them once `modules` are changed or dropped.
pub(crate) unsafe fn swap_modules(
    cx: &mut Ctx<'static>,
    modules: &[(usize, SourceModule)],
    (were, are): (&[Span], &[Span]),
) -> bool {
    for (m, new) in modules {
        // SAFETY: the caller's.
        cx.modules[*m] = unsafe { &*(new as *const SourceModule) };
        // Found by place in the module's text.
        cx.decorator_scopes.borrow_mut().remove(m);
    }
    modules.iter().all(|(m, new)| {
        let of = |places: &[Span]| -> Vec<_> {
            (places.iter().copied())
                .filter(|p| p.file == new.file)
                .collect()
        };
        crate::body::arrays_written_again(cx, *m, &of(were), &of(are))
    })
}

/// Checks the bodies of `defs` again in `cx`: their first checks undone, all at once
/// (`recheck::forget_all`), each given its new declaration (`swap`) and checked again in the
/// order of the first checks, and what they now reach of std walked. `Err` when an edit changes
/// what other bodies' checks read of its function (`signature`), or makes std code live that the
/// kept check did not check or load. `Ok`: how many diagnostics the context had before the
/// bodies were checked again (the edited bodies' own went with their first checks).
pub(crate) fn check_again(
    cx: &mut Ctx<'static>,
    defs: &[DefId],
    mut swap: impl FnMut(&mut Ctx<'static>, DefId) -> Result<(), String>,
) -> Result<usize, String> {
    // The clone checks on this thread: how deep its checks nest is measured from here.
    cx.stack_base = crate::stack_address();
    let name = |cx: &Ctx, d: DefId| match cx.global(d) {
        Some(g) => g.name.clone(),
        None => cx.fn_info(d).name.clone(),
    };
    let mut order: Vec<(usize, DefId)> = vec![];
    for &d in defs {
        let at = crate::body::recheck::recorded_at(cx, d);
        order.push((
            at.ok_or_else(|| format!("`{}` was not recorded", name(cx, d)))?,
            d,
        ));
    }
    order.sort_by_key(|&(at, d)| (at, d.0));
    let before: Vec<_> = defs.iter().map(|&d| (d, signature(cx, d))).collect();
    if let Err(d) = crate::body::recheck::forget_all(cx, defs) {
        return Err(format!("`{}` was not recorded", name(cx, d)));
    }
    let from = cx.diags.len();
    for &(_, d) in &order {
        swap(cx, d)?;
    }
    for &(_, d) in &order {
        match cx.global(d).is_some() {
            true => crate::body::ensure_global(cx, d),
            false => crate::body::ensure_body(cx, d),
        }
    }
    crate::body::recheck::put_back(cx);
    if let Some(why) = crate::body::recheck::made_otherwise(cx) {
        return Err(why);
    }
    for (d, sig) in before {
        if !same_signature(cx, d, &sig) {
            return Err(format!(
                "the edit changes what other code sees of `{}`: its type, what it returns or throws",
                name(cx, d)
            ));
        }
    }
    if crate::body::lazy_std::reach_again(cx, defs) {
        return Err("the edit reaches std code the kept check did not check or load".into());
    }
    Ok(from)
}

/// The passes after the bodies' check, on a context whose edited bodies were checked again;
/// any diagnostic past the first `from` refuses the reload. The program and its diagnostics.
pub(crate) fn finish(
    cx: Ctx<'static>,
    opts: crate::CheckOptions,
    from: usize,
    assumed: Assumed,
) -> Result<(Box<crate::hir::Program>, velt_common::Diagnostics), String> {
    let r = crate::kept_reload::reanalyze(cx, opts, from, assumed);
    crate::timings::finish();
    r.map(|(program, diags)| (Box::new(program), diags))
        .map_err(|why| format!("the cold check: {why}"))
}
