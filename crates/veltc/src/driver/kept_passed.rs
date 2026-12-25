//! What callers pass a kept function (`velt_opt::Passed`): the one question of a version that has no
//! answer while the program is lowered, as every function has to be there. It is the last a version
//! asks. One whose other answers are the same is taken, and looked at again when all are there.

use std::collections::{HashMap, HashSet};

use velt_build_cache::versions::VersionId;
use velt_opt::{KeptPasses, Passed};
use velt_vir::vir::{self, FuncId, Function};
use velt_vir::PassEnd;

use super::kept_fns::{list, lock, Lowered, Store};

/// The question.
pub(super) const PASSED: &[u8] = b"\x06passed";

/// A test keeps the functions that are passed something else (debug assertions only).
fn spoilt() -> bool {
    cfg!(debug_assertions) && std::env::var_os("VELT_KEPT_SPOIL").is_some_and(|s| s == "passed")
}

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
        let kept = (pass.taken.iter())
            .map(|(f, n)| {
                let symbol = pass.funcs[f.0 as usize].symbol.as_str();
                (symbol, self.passes(found[*n as usize])[0])
            })
            .collect();
        let all = Passed::of(
            &pass.funcs,
            pass.statics,
            &KeptPasses::read(&pass.funcs, &kept),
        );
        let mut out = vec![];
        for (f, n) in &pass.taken {
            let passed = all.said(&pass.funcs[f.0 as usize].symbol);
            let id = &mut found[*n as usize];
            if self.passes(*id)[1] == passed {
                continue;
            }
            match self.passed_that(*id, &passed) {
                Some(other) => *id = other,
                None if spoilt() => {}
                None => out.push(*f),
            }
        }
        out
    }
}

/// By symbol, what each function passes others and what it is passed.
type Passes = HashMap<String, [Vec<u8>; 2]>;

/// What the callers of each function of `program` pass it, for the optimizer, and for the store that of
/// each made. An error where a kept one is passed something else than its code was made for.
pub(super) fn before_optimizing(
    l: &Lowered,
    program: &vir::Program,
) -> Result<(Passed, Passes), String> {
    let funcs: Vec<&Function> = program.funcs.iter().collect();
    let found = lock(&l.store.found);
    let kept: Vec<(&str, [&[u8]; 2])> = (l.out.taken.iter())
        .map(|(symbol, n)| (symbol.as_str(), l.store.passes(found[*n as usize])))
        .collect();
    let passes = kept.iter().map(|(s, [passes, _])| (*s, *passes)).collect();
    let all = Passed::of(&funcs, &program.statics, &KeptPasses::read(&funcs, &passes));
    if let Some((symbol, _)) = kept.iter().find(|(s, [_, was])| *was != all.said(s)) {
        return Err(format!("`{symbol}` is called with other constants"));
    }
    let made: HashSet<&str> = l.out.made.iter().map(|m| m.symbol.as_str()).collect();
    // The tables of the program: this build makes those that a kept function names.
    let named: HashSet<_> = l.out.statics.iter().map(|(s, _)| *s).collect();
    let made = (program.funcs.iter())
        .filter(|f| made.contains(f.symbol.as_str()))
        .map(|f| {
            let passes =
                velt_opt::passes(f, &program.funcs, &program.statics, |s| named.contains(&s));
            (f.symbol.clone(), [passes, all.said(&f.symbol)])
        })
        .collect();
    Ok((all, made))
}
