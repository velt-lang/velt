//! What callers pass a kept function (`velt_opt::Passed`): the one question of a version that has no
//! answer while the program is lowered, as every function has to be there. It is the last a version
//! asks. One whose other answers are the same is taken, and looked at again when all are there.

use std::collections::{HashMap, HashSet};

use velt_build_cache::versions::VersionId;
use velt_opt::{KeptCalls, Passed};
use velt_vir::vir::{self, FuncId, Function};
use velt_vir::PassEnd;

use super::kept_fns::{list, lock, Lowered, Store};

/// The question.
pub(super) const PASSED: &[u8] = b"\x06passed";

impl Store {
    /// What version `id` passes the functions it calls, and what it was passed.
    fn passes(&self, id: VersionId) -> [&[u8]; 2] {
        let extra = self.kept.outside(id).and_then(|of| list(of.frame?));
        let extra = extra.unwrap_or_default();
        [3, 4].map(|i| extra.get(i).copied().unwrap_or_default())
    }

    /// The version of `id`'s function that has the same answers but was passed `passed`.
    pub(super) fn passed_that(&self, id: VersionId, passed: &[u8]) -> Option<VersionId> {
        let function = self.kept.version(id)?.function;
        (self.kept.versions(function))
            .filter(|other| !self.is_mark(*other) && self.passes(*other)[1] == passed)
            // All it can have in common with `id` was asked.
            .find(|other| self.fits(*other, &mut |_| None))
    }

    /// The functions of `pass` that were taken and are passed something else than their version was.
    /// Those with a version for that have it from now on; the others are given back.
    pub(super) fn passed_others(&self, pass: &PassEnd) -> Vec<FuncId> {
        let mut found = lock(&self.found);
        let mut kept = KeptCalls::default();
        for (f, n) in &pass.taken {
            let passes = self.passes(found[*n as usize])[0].to_vec();
            let symbol = pass.funcs[f.0 as usize].symbol.clone();
            kept.passes.insert(symbol, passes);
        }
        let all = Passed::of(&pass.funcs, pass.statics, &kept.passes);
        let mut out = vec![];
        for (f, n) in &pass.taken {
            let passed = all.said(&pass.funcs[f.0 as usize].symbol);
            let id = &mut found[*n as usize];
            if self.passes(*id)[1] == passed {
                continue;
            }
            match self.passed_that(*id, &passed) {
                Some(other) => *id = other,
                None => out.push(*f),
            }
        }
        out
    }
}

/// What each function of `program` that isn't kept passes and is passed, as the optimizer is given it.
/// An error where a kept one is passed something else than its code was made for.
pub(super) fn before_optimizing(
    l: &Lowered,
    program: &vir::Program,
    kept: &KeptCalls,
) -> Result<HashMap<String, [Vec<u8>; 2]>, String> {
    let funcs: Vec<&Function> = program.funcs.iter().collect();
    let all = Passed::of(&funcs, &program.statics, &kept.passes);
    let found = lock(&l.store.found);
    for (symbol, n) in &l.out.taken {
        if l.store.passes(found[*n as usize])[1] != all.said(symbol) {
            return Err(format!("`{symbol}` is called with other constants"));
        }
    }
    let named: HashSet<_> = l.out.statics.iter().map(|(s, _)| *s).collect();
    let made = l.out.made.iter().map(|m| m.symbol.as_str());
    let made: HashSet<&str> = made.collect();
    Ok((program.funcs.iter())
        .filter(|f| made.contains(f.symbol.as_str()))
        .map(|f| {
            let passes =
                velt_opt::passes(f, &program.funcs, &program.statics, |s| named.contains(&s));
            (f.symbol.clone(), [passes, all.said(&f.symbol)])
        })
        .collect())
}
