//! What the `with` checks keep of a finished unit (`crate::units`, #7066): the summaries
//! ([`super::summary`]) of its functions that no program can change, so that a check by units
//! neither summarizes them again nor looks into them for what else they run.
//!
//! What one body does and what the whole program makes of it are apart: the unit keeps the first
//! per definition ([`Summaries::settled`](crate::units::Summaries)), with everything the answer
//! was read from, and a later unit's check drops those whose answer is another in its program.
//!
//! A summary is *settled* when
//! - the body calls nothing whose target a program can add to: no interface's, type parameter's or
//!   virtual method ([`dispatched`]), and it makes no closure (one stored in an object is what such
//!   a call may run, and has a summary only in a program with that call);
//! - whether a value of an argument's type holds a shared value is told by the type itself, or it
//!   does not and only a subclass the program adds could: the classes asked are kept
//!   ([`Settled::classes`]);
//! - every function of the unit it runs is settled.

use rustc_hash::{FxHashMap, FxHashSet};

use super::dispatch::program_fns;
use super::regions::{holds_shared_by, subclasses};
use super::summary::{Summaries, Summary};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, ExprKind as E, TyId, TyKind};
use crate::units::Stage;

/// A settled summary, and what it was read from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Settled {
    pub(super) sum: Summary,
    /// The functions of the unit the body runs or gives as a value.
    pub(super) runs: Vec<DefId>,
    /// The classes a subclass with a shared value of its own would change it through.
    ///
    /// No test shows a program where this counts, as none is known. Of the 1,075 summaries of std's
    /// that ask about a class, 28 come out otherwise when it holds a shared value: JSON's writers
    /// (`StringBuilder`), the URL parser's and a generator's `throw`. The first are internal to
    /// std, whose functions that call them come out the same either way in every program tried,
    /// and `Generator` can't be extended. A public one that joins them would make a wrong answer
    /// without this.
    pub(super) classes: Vec<DefId>,
}

/// What the unit keeps for these checks.
#[derive(Clone, Debug, Default)]
pub(crate) struct OfUnit {
    pub(super) settled: FxHashMap<DefId, Settled>,
    /// The functions each closure of the unit names as values ([`super::asked`]), for those that
    /// name one.
    pub(super) named: FxHashMap<DefId, Vec<DefId>>,
}

/// What is kept of the unit `cx` is, whose definitions are finished and frozen.
pub(crate) fn of(cx: &mut Ctx) -> OfUnit {
    let sums = Summaries::compute(cx, None);
    let fns = program_fns(cx);
    let mut out = OfUnit::default();
    for &d in &fns {
        if let Some(s) = sums.get(d) {
            if let Some((runs, classes)) = reads(cx, d) {
                let sum = s.clone();
                let settled = Settled { sum, runs, classes };
                out.settled.insert(d, settled);
            }
        }
        if cx.fn_info(d).kind == crate::defs::FnKind::Closure {
            let names = match cx.defs.get(d.0 as usize) {
                Some(Some(Def::Fn(f))) => super::asked::named_in(f),
                _ => vec![],
            };
            if !names.is_empty() {
                out.named.insert(d, names);
            }
        }
    }
    // One that runs a function with a body that isn't settled is not either.
    let has_body = |d: DefId| matches!(cx.defs.get(d.0 as usize), Some(Some(Def::Fn(_))));
    let open: Vec<DefId> = (out.settled.values())
        .flat_map(|s| s.runs.iter().copied())
        .filter(|g| !out.settled.contains_key(g) && has_body(*g))
        .collect();
    for d in and_callers(&out.settled, open) {
        out.settled.remove(&d);
    }
    out
}

/// `gone` and every function that runs one of them, directly or through others.
fn and_callers(settled: &FxHashMap<DefId, Settled>, gone: Vec<DefId>) -> FxHashSet<DefId> {
    if gone.is_empty() {
        return FxHashSet::default();
    }
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (&d, s) in settled.iter() {
        for &g in &s.runs {
            callers.entry(g).or_default().push(d);
        }
    }
    let (mut todo, mut seen) = (gone, FxHashSet::default());
    while let Some(g) = todo.pop() {
        if seen.insert(g) {
            todo.extend(callers.get(&g).into_iter().flatten());
        }
    }
    seen
}

/// The functions closure `d` of the unit names as values, when it is as the unit has it.
pub(super) fn named<'a>(cx: &'a Ctx, d: DefId) -> Option<&'a [DefId]> {
    if cx.units_stage != Stage::App || !cx.is_frozen(d) {
        return None;
    }
    let named = &cx.unit_sums.locked.get().named;
    Some(named.get(&d).map_or(&[], |v| v.as_slice()))
}

/// The functions body `d` runs or gives as a value, and the classes its answer depends on;
/// `None` when a program can change it (module docs).
fn reads(cx: &mut Ctx, d: DefId) -> Option<(Vec<DefId>, Vec<DefId>)> {
    let (mut runs, mut args, mut open) = (vec![], vec![], false);
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return None;
    };
    crate::visit_ref::exprs(&f.body.block, &mut |e| match &e.kind {
        E::Closure(_) => open = true,
        E::FnRef(g, _) => runs.push(*g),
        E::Call { callee, args: xs } => {
            open |= super::dispatch::dispatched(callee);
            if let crate::hir::Callee::Def(g, _) = callee {
                runs.push(*g);
            }
            args.extend(xs.iter().map(|x| x.ty));
        }
        E::New { def, args: xs, .. } => {
            if let Some(c) = cx.adt(*def).and_then(|a| a.ctor) {
                runs.push(c);
                // The new object, as `Dispatch::as_ctor_call` gives it.
                if let Some(Some(Def::Fn(g))) = cx.defs.get(c.0 as usize) {
                    args.extend(g.params.first().map(|p| p.ty));
                }
            }
            args.extend(xs.iter().map(|x| x.ty));
        }
        _ => {}
    });
    if open {
        return None;
    }
    args.sort_unstable();
    args.dedup();
    let mut classes = vec![];
    for t in args {
        classes.extend(shared_by(cx, t)?);
    }
    for v in [&mut runs, &mut classes] {
        v.sort_unstable();
        v.dedup();
    }
    Some((runs, classes))
}

/// The classes whose subclasses decide whether a value of `t` holds a shared value, when none of
/// the unit's makes it so; `None` when one does (a program may not have it).
fn shared_by(cx: &mut Ctx, t: TyId) -> Option<Vec<DefId>> {
    if holds_shared_by(cx, t, &mut |_, _| vec![]) {
        return Some(vec![]);
    }
    let mut asked = vec![];
    let held = holds_shared_by(cx, t, &mut |cx, d| {
        asked.push(d);
        subclasses(cx, d)
    });
    (!held).then_some(asked)
}

/// The functions of the unit whose settled summaries hold in this check, a later unit's.
#[derive(Default)]
pub(super) struct Holding {
    on: bool,
    /// Those whose summary doesn't: this check has another body of theirs, or of one they run
    /// (`crate::units::glue`), or its program extends a class theirs depends on.
    gone: FxHashSet<DefId>,
}

impl Holding {
    pub(super) fn find(cx: &Ctx) -> Holding {
        if cx.units_stage != Stage::App {
            return Holding::default();
        }
        let settled = &cx.unit_sums.locked.get().settled;
        let mut gone: Vec<DefId> = cx.unit_glue.iter().copied().collect();
        let extended = extended(cx);
        if !extended.is_empty() {
            let changed = |s: &Settled| s.classes.iter().any(|c| extended.contains(c));
            gone.extend(settled.iter().filter(|(_, s)| changed(s)).map(|(d, _)| *d));
        }
        Holding {
            on: true,
            gone: and_callers(settled, gone),
        }
    }

    /// The summary of `d`, when it is one of them.
    pub(super) fn get<'a>(&self, cx: &'a Ctx, d: DefId) -> Option<&'a Summary> {
        if !self.on || self.gone.contains(&d) {
            return None;
        }
        cx.unit_sums.locked.get().settled.get(&d).map(|s| &s.sum)
    }
}

/// The classes of the unit that a class of the program extends, directly or not.
fn extended(cx: &Ctx) -> FxHashSet<DefId> {
    let mut out = FxHashSet::default();
    for i in cx.unit_base as usize..cx.info.len() {
        let mut base = match &cx.info[i] {
            DefInfo::Adt(a) => a.base,
            _ => None,
        };
        while let Some(TyKind::Adt(b, _)) = base.map(|b| cx.ty.kind(b)) {
            if !out.insert(*b) {
                break;
            }
            base = cx.adt(*b).and_then(|a| a.base);
        }
    }
    out
}

/// `VELT_UNITS_KEPT_CHECK`: the summaries `s`, some of them the unit's, are those of a check that
/// summarized every function (`whole`).
pub(super) fn check(cx: &Ctx, s: &Summaries, whole: &Summaries) {
    for (d, sum) in s.sums.iter() {
        let was = whole.sums.get(d);
        assert!(
            was == Some(sum),
            "ICE: the unit's summary of `{}` is not this program's: {sum:?}, not {was:?}",
            cx.fn_info(*d).name
        );
    }
}

crate::units::codec::structs! {
    Settled { sum, runs, classes }
    OfUnit { settled, named }
}

#[cfg(test)]
#[path = "of_unit_tests.rs"]
mod tests;
