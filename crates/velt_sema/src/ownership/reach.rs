//! Which functions reach a function: by a call, a value of it, a constant that holds it, a closure
//! known by its type (`super::worklist::named_by`), a slot it may be called through, or the code
//! generated for them; however far. For the checks a reload asks again (`crate::kept_checks`).

use rustc_hash::{FxHashMap, FxHashSet};

use super::mutation::Dispatch;
use super::worklist::named_by;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, ExprKind as E};

/// Who names whom, each function as the one outside every other it is in.
pub(crate) struct Reach {
    readers: FxHashMap<DefId, Vec<DefId>>,
    /// By method: the methods and interfaces a call of which may run it.
    slots: FxHashMap<DefId, Vec<usize>>,
    called: Vec<Vec<DefId>>,
}

impl Reach {
    pub(crate) fn of(cx: &mut Ctx) -> Reach {
        let mut readers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for d in cx.unit_fns() {
            let by = outer(cx, d);
            for r in named_by(cx, d, true) {
                let all = readers.entry(r).or_default();
                if all.last() != Some(&by) {
                    all.push(by);
                }
            }
        }
        // A variable of a module names what its initializer does: a call through it runs that.
        for i in 0..cx.info.len() {
            let g = DefId(i as u32);
            for d in named_by_variable(cx, g) {
                readers.entry(d).or_default().push(g);
            }
        }
        for ((g, _), body) in &cx.gen.binding.bound {
            readers.entry(*body).or_default().push(*g);
        }
        let dispatch = Dispatch::new(cx);
        let mut called = vec![vec![]; dispatch.len()];
        for (d, groups) in dispatch.slots() {
            for g in groups {
                called[g].push(d);
            }
        }
        Reach {
            readers,
            slots: dispatch.membership(),
            called,
        }
    }

    /// The functions outside every other that are among `of`, have a closure there, or reach one.
    pub(crate) fn up(&self, cx: &Ctx, of: &[DefId]) -> FxHashSet<DefId> {
        let mut closures: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for &c in cx.kept_fns.parents.keys() {
            closures.entry(outer(cx, c)).or_default().push(c);
        }
        let mut up = FxHashSet::default();
        let mut work: Vec<DefId> = of.iter().map(|d| outer(cx, *d)).collect();
        while let Some(d) = work.pop() {
            if !up.insert(d) {
                continue;
            }
            for m in std::iter::once(&d).chain(closures.get(&d).into_iter().flatten()) {
                // A method that begins to change what it is given has another mode, which its callers'
                // own check sees; this is for one that begins to run a hook. No program is known that
                // shows it: the edits tried change the method's mode too, and are built cold.
                let slots = self.slots.get(m).into_iter().flatten();
                let through = slots.flat_map(|g| &self.called[*g]);
                for named in std::iter::once(m).chain(through) {
                    work.extend(self.readers.get(named).into_iter().flatten());
                }
            }
        }
        up
    }
}

/// Everything below `seeds`, by the same steps: what they and all below them name, however far.
pub(crate) fn below(cx: &mut Ctx, seeds: Vec<DefId>) -> FxHashSet<DefId> {
    let dispatch = Dispatch::new(cx);
    let slots = dispatch.slots();
    let mut generated: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for ((g, _), body) in &cx.gen.binding.bound {
        generated.entry(*g).or_default().push(*body);
    }
    let mut below = FxHashSet::default();
    let mut work = seeds;
    while let Some(d) = work.pop() {
        if !below.insert(d) {
            continue;
        }
        work.extend(named_by(cx, d, true));
        work.extend(named_by_variable(cx, d));
        work.extend(generated.get(&d).into_iter().flatten());
        for g in slots.get(&d).into_iter().flatten() {
            work.extend(dispatch.members(*g));
        }
    }
    below
}

/// What the initializer of `d`, a variable of a module, names.
fn named_by_variable(cx: &Ctx, d: DefId) -> Vec<DefId> {
    let DefInfo::Global(info) = &cx.info[d.0 as usize] else {
        return vec![];
    };
    let init = match &cx.defs[d.0 as usize] {
        Some(Def::Global(g)) => Some(&g.init),
        _ => info.init.as_ref(),
    };
    let mut named = vec![];
    if let Some(init) = init {
        crate::visit_ref::exprs_in(init, &mut |e| {
            if let E::Closure(d) | E::FnRef(d, _) | E::Global(d) = &e.kind {
                named.push(*d);
            }
        });
    }
    named
}

/// The function outside every other that `d` is in.
pub(crate) fn outer(cx: &Ctx, mut d: DefId) -> DefId {
    while let Some(&p) = cx.kept_fns.parents.get(&d) {
        d = p;
    }
    d
}
