//! The edited bodies of a reload checked again in the kept check's context (`crate::kept`), and what they reach of
//! std then.

use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::kept_reload::{same_signature, signature};
use crate::kept_self_consts::{leads_back, names};

/// The passes after the bodies' check, on a context whose edited bodies were checked again;
/// any diagnostic past the first `from` refuses the reload. The program and its diagnostics.
pub(crate) fn finish(
    cx: Ctx<'static>,
    opts: crate::CheckOptions,
    from: usize,
    assumed: crate::body::lazy_std::Assumed,
) -> Result<(Box<crate::hir::Program>, velt_common::Diagnostics), String> {
    let r = crate::kept_reload::reanalyze(cx, opts, from, assumed);
    crate::timings::finish();
    if let Some(why) = crate::kept_rules::mistrusted() {
        return Err(why.into());
    }
    r.map(|(program, diags)| (Box::new(program), diags))
        .map_err(|why| format!("the cold check: {why}"))
}

/// What is left of a check after its passes, but for the program: where it starts, and its generated code. `Err`: it
/// isn't at its end.
pub(crate) fn ended(
    cx: &mut Ctx,
    opts: crate::CheckOptions,
    before: usize,
    assumed: &mut crate::body::lazy_std::Assumed,
) -> Result<(Option<DefId>, crate::generated::bind::Bound), String> {
    cx.report_missing_hooks();
    let root_mod = cx.modules[cx.root];
    let entry = crate::main_fn::check_main(cx, cx.root, root_mod, opts.require_main);
    crate::lock_copies::check(cx, entry);
    crate::alias_expand::check_unused_aliases(cx);
    if cx.diags.len() > before || crate::error_count(cx) > 0 {
        let d = (cx.diags.get(before)).or_else(|| cx.diags.iter().find(|d| d.is_error()));
        return Err(format!(
            "it reports something: {}",
            d.map_or("", |d| &d.message)
        ));
    }
    let left = crate::timings::pass("kept: unfinished", || {
        crate::rounds::unfinished(cx, assumed)
    });
    if let Some(why) = left {
        return Err(why.into());
    }
    crate::union_views::finish(cx);
    cx.upcast_writes();
    if cx.checked_again(false).is_some() {
        return Err("another round".into());
    }
    let Ok(generated) = crate::generated::instances(cx) else {
        return Err("generated code".into());
    };
    Ok((entry, generated))
}

/// Checks the bodies of `defs` again in `cx`: their first checks undone, all at once
/// (`recheck::forget_all`), each given its new declaration (`swap`) and checked again in the
/// order of the first checks. `Err` when an edit changes what other bodies' checks read of its function
/// (`signature`). `more` are checked for the first time, `gone` no more. `Ok`: how many diagnostics there were before the bodies were checked again.
pub(crate) fn check_again(
    cx: &mut Ctx<'static>,
    defs: &[DefId],
    (more, gone): (&[DefId], &[DefId]),
    mut swap: impl FnMut(&mut Ctx<'static>, DefId) -> Result<(), String>,
) -> Result<usize, String> {
    // The clone checks on this thread: how deep its checks nest is measured from here.
    cx.stack_base = crate::stack_address();
    let name = |cx: &Ctx, d: DefId| match cx.global(d) {
        Some(g) => g.name.clone(),
        None => cx.fn_info(d).name.clone(),
    };
    let mut order: Vec<(usize, DefId)> = vec![];
    for &d in defs.iter().chain(gone) {
        let at = crate::body::recheck::recorded_at(cx, d);
        order.push((
            at.ok_or_else(|| format!("`{}` was not recorded", name(cx, d)))?,
            d,
        ));
    }
    order.sort_by_key(|&(at, d)| (at, d.0));
    let before: Vec<_> = defs.iter().map(|&d| (d, signature(cx, d))).collect();
    let named: Vec<_> = defs.iter().map(|&d| (d, names(cx, d))).collect();
    // The edited constants that were in the module state.
    let stored = |cx: &Ctx, d: DefId| cx.global(d).is_some_and(|g| g.stored && !g.mutable);
    let were: Vec<DefId> = defs.iter().copied().filter(|&d| stored(cx, d)).collect();
    let pure = crate::body::pure_init::asked(cx, defs);
    order.retain(|(_, d)| !gone.contains(d));
    let all: Vec<DefId> = defs.iter().chain(gone).copied().collect();
    crate::kept_views::note(cx, &all);
    let left = crate::body::recheck::to_leave(cx, gone);
    if let Err(d) = crate::body::recheck::forget_all(cx, &all) {
        return Err(format!("`{}` was not recorded", name(cx, d)));
    }
    crate::body::recheck::leave_empty(cx, left);
    let from = cx.diags.len();
    for &(_, d) in &order {
        swap(cx, d)?;
    }
    crate::body::before_more(cx, more);
    for &(_, d) in &order {
        match cx.global(d).is_some() {
            true => crate::body::ensure_global(cx, d),
            false => crate::body::ensure_body(cx, d),
        }
    }
    for &d in more {
        if cx.try_fn(d).is_some() {
            crate::body::ensure_body(cx, d);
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
    for (d, named) in named {
        let was = |n: DefId| match defs.contains(&n) {
            true => were.contains(&n),
            false => stored(cx, n),
        };
        if let Some(why) = leads_back(cx, d, &named, &was) {
            return Err(why);
        }
    }
    crate::body::pure_init::as_asked(cx, &pure)?;
    refused(cx)?;
    Ok(from)
}

/// Why the reload can't go on from the bodies checked again, or from what they reach.
fn refused(cx: &mut Ctx) -> Result<(), String> {
    if let Some(why) = cx.recheck_refused() {
        return Err(why);
    }
    if cx.load_refused() || cx.std_missed {
        return Err("the edit needs a std module that changes what was checked without it".into());
    }
    // (One with a class that code in the program matches on, which isn't edited: the text of an `any`.)
    if crate::units::asked::answered_otherwise_since(cx, cx.for_reload.had) {
        return Err("the edit needs a std module with a type that code asked about".into());
    }
    Ok(())
}

/// Walks what the bodies of `defs`, checked again ([`check_again`]), reach of std; what of it wasn't loaded or
/// checked is now. Is that more than the kept check has? `Err` when it can't be loaded late.
pub(crate) fn reaches_more(cx: &mut Ctx, defs: &[DefId]) -> Result<bool, String> {
    let more = crate::body::lazy_std::reach_again(cx, defs);
    refused(cx)?;
    Ok(more)
}

/// May the text `s` be the name of a member, a module or a function, or a format of `console.log`?
pub(crate) fn may_name(s: &str) -> bool {
    s.contains('%') || !s.is_empty() && !s.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    /// What code of std a program needs goes by names and formats among its texts.
    #[test]
    fn a_text_of_several_words_names_nothing() {
        for name in [
            "toJSON",
            "call",
            "x-y",
            "std/lang/a::b",
            "%o",
            "at %d of it",
            "50 %",
        ] {
            assert!(super::may_name(name), "{name}");
        }
        for text in ["", "a text", "Something to press: by the pointer.", " x"] {
            assert!(!super::may_name(text), "{text}");
        }
    }
}
