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

use super::patch::{call_reads, getter_read, modes_of};

/// The std functions raised so far for what they call.
#[derive(Default)]
pub(super) struct StdCallers {
    /// The functions of std's unit whose callers were looked at, with the modes they had then.
    seen: FxHashMap<DefId, Vec<PassMode>>,
    /// The same of its interfaces' slots, as `units::raised` keeps them.
    slots: FxHashMap<(DefId, u32), (bool, Vec<PassMode>)>,
    /// The program's implementations of std's interfaces, by the function that reads a field: the
    /// std functions that read it, found when first asked for ([`Calls::fields`]).
    added: Option<FxHashMap<DefId, Vec<DefId>>>,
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
        if self.added.is_none() {
            crate::body::lazy_std::prepare_walk(cx);
            let added = added(cx);
            if crate::body::lazy_std::kept_check() {
                check_kept(cx, &added);
            }
            self.added = Some(added);
        }
        while let Some(d) = work.pop() {
            let callers = callers_in_std(cx, self.added.as_ref(), d);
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

/// What the calls of a finished unit's functions read, kept with the unit.
#[derive(Clone, Debug, Default)]
pub(crate) struct Calls {
    /// By function or interface: the unit's functions that call it.
    pub(crate) callers: FxHashMap<DefId, Vec<DefId>>,
    /// By interface: the slots its fields are read through, each with the function that does.
    fields: FxHashMap<DefId, Vec<(u32, DefId)>>,
}

/// [`Calls`] of the unit `cx` is.
pub(crate) fn of_unit(cx: &Ctx) -> Calls {
    let mut out = Calls::default();
    for &c in &cx.fn_defs {
        if cx.fn_info(c).state != crate::defs::BodyState::Done {
            continue;
        }
        for d in called_by(cx, c) {
            out.callers.entry(d).or_default().push(c);
        }
        if let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] {
            crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
                if let Some((d, slot)) = getter_read(cx, e) {
                    let fields = out.fields.entry(d).or_default();
                    if fields.last() != Some(&(slot, c)) {
                        fields.push((slot, c));
                    }
                }
            });
        }
    }
    out
}

/// [`StdCallers::added`].
pub(super) fn added(cx: &Ctx) -> FxHashMap<DefId, Vec<DefId>> {
    let mut out: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    let fields = &cx.unit_sums.calls.get().fields;
    for i in cx.impls.iter().skip(cx.unit_sums.impls as usize) {
        for &(slot, c) in fields.get(&i.iface).into_iter().flatten() {
            if let Some(&m) = i.methods.get(slot as usize) {
                out.entry(m).or_default().push(c);
            }
        }
    }
    out
}

/// The std functions that call `d`: of those the program has, as std's unit has them.
pub(super) fn callers_in_std(cx: &Ctx, added: Option<&FxHashMap<DefId, Vec<DefId>>>, d: DefId) -> Vec<DefId> {
    let mut out: Vec<DefId> = (cx.unit_sums.calls.get().callers.get(&d).into_iter())
        .chain(added.and_then(|a| a.get(&d)))
        .flatten()
        .copied()
        .filter(|&c| crate::body::lazy_std::walks(cx, c) && !cx.of_unit(c))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// `VELT_UNITS_KEPT_CHECK`: [`callers_in_std`] are those reading std's bodies finds.
fn check_kept(cx: &Ctx, added: &FxHashMap<DefId, Vec<DefId>>) {
    let mut found: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for c in cx.std_code() {
        if !cx.of_unit(c) {
            for d in called_by(cx, c) {
                found.entry(d).or_default().push(c);
            }
        }
    }
    let kept = cx.unit_sums.calls.get().callers.keys();
    let all: FxHashSet<DefId> = kept
        .chain(added.keys())
        .chain(found.keys())
        .copied()
        .collect();
    for d in all {
        let mut read = found.remove(&d).unwrap_or_default();
        read.sort_unstable();
        let kept = callers_in_std(cx, Some(added), d);
        assert_eq!(
            kept, read,
            "ICE: std's unit keeps other callers of {d:?} than its bodies have"
        );
    }
}

crate::units::codec::structs! {
    Calls { callers, fields }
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
