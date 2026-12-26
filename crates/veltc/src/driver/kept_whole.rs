//! Kept functions and std's objects in the build cache (`std_cache::serve`). An object holds the
//! bodies of the small functions its own calls, and is found by them, so a build needs them whole:
//! a kept one is code without a body, and the build would compile the caller that every other build
//! links. Those a function of std that is lowered calls are lowered too.

use velt_opt::KeptCalls;
use velt_vir::vir::{self, FuncId, Inline};
use velt_vir::PassEnd;

use super::kept_fns::{list, lock, Store};
use super::std_cache::{held_by_callers, is_std, referenced};
use super::Session;

/// The place in a version's extra of whether callers' objects hold its body.
const SMALL: usize = 5;

impl Store {
    /// The functions of `pass` that were taken and whose body the key of a lowered function's object
    /// has.
    pub(super) fn held_by_others(&self, pass: &PassEnd) -> Vec<FuncId> {
        let found = lock(&self.found);
        let mut taken = vec![None; pass.funcs.len()];
        for (f, n) in &pass.taken {
            taken[f.0 as usize] = Some(found[*n as usize]);
        }
        let small = |f: usize| {
            let extra = taken[f].and_then(|id| list(self.kept.outside(id)?.frame?));
            extra.is_some_and(|e| e.get(SMALL).is_some_and(|small| !small.is_empty()))
        };
        let mut out = vec![];
        // An object holds what those it holds call, too: also glue, which isn't std's by name.
        let mut seen = vec![false; pass.funcs.len()];
        let mut work: Vec<usize> = (0..pass.funcs.len())
            .filter(|&f| taken[f].is_none() && is_std(pass.funcs[f]))
            .collect();
        while let Some(f) = work.pop() {
            for callee in referenced(pass.funcs[f]) {
                if std::mem::replace(&mut seen[callee], true) {
                    continue;
                }
                match taken[callee] {
                    Some(_) if small(callee) => out.push(FuncId(callee as u32)),
                    None if held_by_callers(pass.funcs[callee]) => work.push(callee),
                    _ => {}
                }
            }
        }
        out.sort_unstable_by_key(|f| f.0);
        out
    }
}

/// Before std's objects are looked for: notes what the optimizer has to know of the functions taken,
/// and which of those made others hold the body of. A function taken is no small one, whatever is
/// left of its body.
pub(super) fn prepare(sess: &mut Session, program: &mut vir::Program) -> KeptCalls {
    let Some(l) = sess.kept_fns.as_mut().and_then(|b| b.lowered.as_mut()) else {
        return KeptCalls::default();
    };
    let mut calls = velt_opt::KeptCalls::default();
    let found = lock(&l.store.found);
    for (symbol, n) in &l.out.taken {
        let of = (l.store.kept.outside(found[*n as usize])).unwrap_or_default();
        let extra = of.frame.and_then(list).unwrap_or_default();
        if extra.get(2).is_some_and(|t| !t.is_empty()) {
            calls.trivial.insert(symbol.clone());
        }
        let of = of
            .calls
            .into_iter()
            .map(|c| String::from_utf8_lossy(c).into_owned());
        calls.calls.insert(symbol.clone(), of.collect());
    }
    drop(found);
    for f in &mut program.funcs {
        if calls.calls.contains_key(&f.symbol) {
            f.inline = Inline::Never;
        } else if held_by_callers(f) {
            l.small.insert(f.symbol.clone());
        }
    }
    l.calls = calls.clone();
    calls
}
