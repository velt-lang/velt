//! In the app's stage of a check by units, std's functions that change what they are given because
//! the program's code does. std's unit settled its modes before any program existed: `value` of
//! `JSON.stringify` is only read there. Where a `toJSON` of the program changes its `this`, the
//! writer generated for the type changes its value, and so does `JSON.stringify`: a whole-program
//! check infers all three together. Here the writer is raised (`super::mutation`'s groups), and
//! this module raises the std functions that call what was raised, and those that call them
//! (`units::raised`), so the program's callers read the modes a whole-program check gives.
//!
//! What counts is what `super::mutation::apply` takes for a change: a parameter handed on where
//! the callee changes it. A closure's parameters stay `Borrow` there as well, and an async
//! function or a generator keeps its own.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, Expr, PassMode};

use super::patch::{call_reads, modes_of};

/// The std functions raised so far for what they call.
#[derive(Default)]
pub(super) struct StdCallers {
    /// The functions of std's unit whose callers were looked at, with the modes they had then.
    seen: FxHashMap<DefId, Vec<PassMode>>,
    /// The same of its interfaces' slots, as `units::raised` keeps them.
    slots: FxHashMap<(DefId, u32), (bool, Vec<PassMode>)>,
    /// Per function or interface: the std functions that call it, found when first asked for.
    callers: Option<FxHashMap<DefId, Vec<DefId>>>,
}

impl StdCallers {
    /// Raise the std functions that call one the program raised since the last time; gives those
    /// raised now, whose readers in the program are to be visited again.
    pub(super) fn raise(&mut self, cx: &mut Ctx) -> FxHashSet<DefId> {
        let mut out = FxHashSet::default();
        if cx.units_stage != crate::units::Stage::App {
            return out;
        }
        let mut work = self.news(cx);
        if work.is_empty() {
            return out;
        }
        if self.callers.is_none() {
            self.callers = Some(callers_in_std(cx));
        }
        while let Some(d) = work.pop() {
            let callers = (self.callers.iter())
                .flat_map(|c| c.get(&d).into_iter().flatten().copied())
                .collect::<Vec<_>>();
            for c in callers {
                cx.unit_sums.raised.callers.insert(c);
                let Some(modes) = grown(cx, c) else {
                    continue;
                };
                cx.raise_modes(c, modes.clone());
                self.seen.insert(c, modes);
                out.insert(c);
                work.push(c);
            }
        }
        out
    }

    /// What the program raised since the last time, in order.
    fn news(&mut self, cx: &Ctx) -> Vec<DefId> {
        let raised = &cx.unit_sums.raised;
        let mut news = vec![];
        for (d, modes) in &raised.fns {
            if self.seen.get(d) != Some(modes) {
                self.seen.insert(*d, modes.clone());
                news.push(*d);
            }
        }
        for (slot, modes) in &raised.slots {
            if self.slots.get(slot) != Some(modes) {
                self.slots.insert(*slot, modes.clone());
                news.push(slot.0);
            }
        }
        news.sort_unstable();
        news.dedup();
        news
    }
}

/// The functions and interfaces whose modes the calls in `d`'s body read.
pub(super) fn called_by(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let mut out = vec![];
    if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
        crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| call_reads(cx, e, &mut out));
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// By what they call: std's functions that the program has.
fn callers_in_std(cx: &mut Ctx) -> FxHashMap<DefId, Vec<DefId>> {
    crate::body::lazy_std::prepare_walk(cx);
    let mut out: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for c in cx.std_code() {
        if cx.of_unit(c) {
            continue;
        }
        for d in called_by(cx, c) {
            out.entry(d).or_default().push(c);
        }
    }
    out
}

/// Once the freeze lifts (`units::raised::apply`): the calls in the body of `d`, which calls
/// something raised, take their arguments as the callees do now, and what it changes by that of its
/// parameters and captures is marked, as a whole-program check has them.
pub(crate) fn patch_body(cx: &mut Ctx, d: DefId) {
    super::infer::with_body(cx, d, |cx, f| {
        let borrowed = super::fn_values::borrowed_fn_locals(cx, d, f);
        let reported = cx.diags.len();
        let block = (&mut f.body.block, f.is_async);
        super::patch::patch_calls(cx, block, &borrowed, &mut FxHashSet::default());
        cx.diags.truncate(reported);
        let evidence = super::evidence::collect_in(cx, d, f);
        super::mutation::captures(cx, d, f, &evidence);
        for p in &f.params {
            f.body.locals[p.local.0 as usize].mutable |= evidence.mutated.contains(&p.local);
        }
        true
    });
}

/// The modes of std's function `d` with what its callees change now, where that is more than it
/// has.
fn grown(cx: &mut Ctx, d: DefId) -> Option<Vec<PassMode>> {
    let info = cx.fn_info(d);
    if info.kind == FnKind::Closure || info.is_async || info.is_generator {
        return None;
    }
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    // The body as std's check left it: only asked, on a copy.
    let mut f = f.clone();
    let borrowed = super::fn_values::borrowed_fn_locals(cx, d, &f);
    let reported = cx.diags.len();
    let block = (&mut f.body.block, false);
    super::patch::patch_calls(cx, block, &borrowed, &mut FxHashSet::default());
    cx.diags.truncate(reported);
    let evidence = super::evidence::collect_in(cx, d, &mut f);
    let mut modes = modes_of(cx, d);
    let mut more = false;
    for (m, p) in modes.iter_mut().zip(&f.params[f.captures.len()..]) {
        if *m == PassMode::Borrow && evidence.mutated.contains(&p.local) {
            (*m, more) = (PassMode::BorrowMut, true);
        }
    }
    more.then_some(modes)
}
