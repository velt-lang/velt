//! A warm version beside the one before it: its numbers, and the interfaces that changed.

use std::time::Instant;

use velt_sema::hir;
use velt_sema::interface::Change;

use crate::driver::Session;

/// [`Session::stand_for`] of `checked`.
pub(super) fn stand_for(checked: &hir::Program) -> Vec<(String, String)> {
    let name = |d: &hir::DefId| match checked.defs.get(d.0 as usize) {
        Some(hir::Def::Fn(f)) if !f.name.starts_with("std/") => Some(f.name.clone()),
        _ => None,
    };
    let pair = |(wrapper, of): (&hir::DefId, &hir::FnWrapped)| match of {
        hir::FnWrapped::Fn(f, _) | hir::FnWrapped::HiddenFn(f, ..) => name(wrapper).zip(name(f)),
        _ => None,
    };
    checked.fn_wrappers.iter().filter_map(pair).collect()
}

/// Gives `checked`, what `kept` made of the save, the numbers of the version whose lowering is kept, which goes by
/// them.
pub(super) fn align_numbers(
    sess: &mut Session,
    kept: &velt_sema::KeptCheck,
    checked: &mut hir::Program,
    files: &[velt_common::FileId],
) {
    let Some(before) = &sess.kept_lowering else {
        return;
    };
    let t = Instant::now();
    let done = kept.align((before.hir(), before.types()), checked, files);
    // Without them its numbers say nothing of the version before.
    if let Ok(velt_sema::Aligned {
        apart: Some(why), ..
    })
    | Err(why) = &done
    {
        sess.splice_refused = Some(why.clone());
        sess.kept_lowering = None;
    }
    sess.aligned = Some(done);
    sess.record("numbers", t);
}

/// The interface summary of `checked`, where the session asks for one and has none yet.
pub(in crate::driver) fn summarize(sess: &mut Session, checked: &hir::Program) {
    if (sess.interfaces.as_ref()).is_some_and(|s| **s == Default::default()) {
        let t = Instant::now();
        let same = (sess.kept_lowering.as_ref()).and_then(|k| k.same_interfaces(checked));
        let of = || velt_sema::interface::Summary::of(checked).into();
        sess.interfaces = Some(same.unwrap_or_else(of));
        sess.record("interfaces", t);
    }
}

/// Does the warm check of an edit of the bodies `edited` (module and name) differ from the running
/// version in more than those functions: a fact of the whole program, or the interface of another
/// function? Then the save is checked cold (`sess.warm_refused`). An edit seldom does that, and the
/// warm check, whose passes read what the bodies' checks left them, seldom is wrong; where it was,
/// such a fact had changed.
pub(super) fn other_interfaces(
    sess: &mut Session,
    checked: &hir::Program,
    edited: &[(String, String)],
) -> bool {
    summarize(sess, checked);
    let (Some(running), Some(now)) = (&sess.running, &sess.interfaces) else {
        return false;
    };
    let others = edited
        .iter()
        .any(|(_, name)| name.starts_with([velt_sema::MORE, velt_sema::GONE]));
    let edited: Vec<&str> = (edited.iter())
        .map(|(_, name)| name.trim_start_matches([velt_sema::MORE, velt_sema::GONE]))
        .collect();
    let mut left = running.changes(now);
    // (Std's code that this version is the first to reach was checked with it, and lowering asks for itself
    // what it was told isn't there.)
    let new = |c: &Change| others && (c.is_of_shapes() || c.is_of_deferred());
    left.retain(|c| !c.is_in(&edited) && !c.is_undeclared() && !new(c));
    let Some(first) = left.first() else {
        return false;
    };
    sess.warm_refused = Some(format!("the edit changes {first}"));
    true
}

/// Is the program's own code (std's files left out) so little that a cold check is quick? One is made
/// of an edit that could be checked warm, once, for what only a cold check looks for
/// (`std_cache/prebuilt_jit.rs` "Warm reloads").
pub(super) fn is_small(kept: &velt_sema::KeptCheck, files: &velt_common::SourceMap) -> bool {
    const SMALL: usize = 100_000;
    let own = files.files().filter(|(id, _)| !kept.std_files.contains(id));
    own.map(|(_, f)| f.text().len()).sum::<usize>() < SMALL
}
