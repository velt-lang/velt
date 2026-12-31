//! Reading the bodies (scan.rs): most of the time what can throw takes. One only reads the program and
//! what is known before any body is read, so they are read on every core, each apart; what they had is
//! taken in one after another, in the order of the definitions (solve.rs), so nothing found depends on
//! the number of threads.

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use velt_sema::hir::{Def, DefId, Expr, FnDef, Program, TyId, TyKind};

use super::promises::Walked;
use super::scan::{KnownCallee, Scan, Views};
use super::settlers::{reject_param, Makers};
use super::solve::{firsts, is_std, Solver};
use super::traps::Makes;
use super::which::arrays_are_stds_own;
use super::{Closures, Source, Viewed};
use crate::lower::known_calls::Calls;

/// How many a thread takes at a time, and with how many it is worth starting some.
const CHUNK: usize = 64;
const FEW: usize = 2_048;

#[cfg(test)]
thread_local! {
    /// How many bodies were read on four threads too, and compared.
    pub(crate) static BESIDE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a body has, or the first values of a class's fields or a constant's.
#[derive(PartialEq)]
pub(super) struct Had {
    /// Its sources.
    pub found: Vec<Source>,
    pub made: Vec<(DefId, Vec<TyId>, TyId)>,
    pub closures: Vec<(DefId, TyId)>,
    pub addresses: Vec<DefId>,
    pub raw: Vec<TyId>,
    pub walked: Option<Walked>,
    pub makes: Makes,
    pub asks_accessors: bool,
    /// Is it a function of std that says that it throws nothing (`Scan::sure`)?
    pub sure: bool,
}

/// What reading one goes by.
struct Reader<'a> {
    p: &'a Program,
    views: &'a Views,
    never_proxies: &'a FxHashSet<DefId>,
    loose_eq: Option<DefId>,
    arrays: Option<&'a Viewed>,
    records: &'a Viewed,
    makers: Makers,
    traps: bool,
    calm: &'a [bool],
    missed: &'a BTreeSet<DefId>,
}

impl Reader<'_> {
    /// What `d` has; `None` for one that has nothing to read, or is calm (calm.rs). `callee`: the closure
    /// that a callee is known to be.
    fn read(&self, d: DefId, callee: &KnownCallee<'_>) -> Option<Had> {
        if self.calm.get(d.0 as usize) == Some(&true) {
            return None;
        }
        let p = self.p;
        let one_error = p.types.one_error.is_some();
        let mut w = Scan::new(p);
        w.views = Some(self.views);
        w.never_proxies = Some(self.never_proxies);
        w.loose_eq = self.loose_eq;
        w.known = one_error.then_some(callee);
        let own = matches!(p.def(d), Def::Fn(f) if arrays_are_stds_own(&f.name));
        w.arrays = self.arrays.filter(|_| !own);
        w.records = Some(self.records);
        w.walked = one_error.then(|| Walked {
            makers: self.makers,
            ..Walked::default()
        });
        match p.def(d) {
            Def::Fn(f) => {
                w.traps = self.traps;
                w.ctor = super::standing::constructs(p, d, f);
                w.sure = is_std(&f.name) && !says_throws(p, f) && !self.missed.contains(&d);
                w.locals = &f.body.locals;
                if let Some(k) = &mut w.walked {
                    k.reject = reject_param(p, f);
                }
                w.block(&f.body.block);
            }
            Def::Adt(a) => firsts(a).for_each(|e| {
                w.stored(e);
                w.value(e);
            }),
            Def::Global(g) => w.value(&g.init),
            _ => return None,
        }
        Some(Had {
            found: w.found,
            made: w.made,
            closures: w.closures,
            addresses: w.addresses,
            raw: w.raw,
            walked: w.walked,
            makes: w.makes,
            asks_accessors: w.asks_accessors,
            sure: w.sure,
        })
    }

    /// What each of `of` has, in their order, on up to `jobs` threads.
    fn all(&self, of: &[DefId], calls: Option<Calls<'_>>, jobs: usize) -> Vec<Option<Had>> {
        let all = self.all_by(CHUNK, FEW, of, calls, jobs);
        #[cfg(test)]
        {
            let beside = self.all_by(7, 0, of, calls, 4);
            assert!(all == beside, "four threads read what one doesn't");
            BESIDE.with(|n| n.set(n.get() + all.iter().flatten().count()));
        }
        all
    }

    fn all_by(
        &self,
        chunk: usize,
        few: usize,
        of: &[DefId],
        calls: Option<Calls<'_>>,
        jobs: usize,
    ) -> Vec<Option<Had>> {
        let parts = crate::parallel::map_chunks_deep(of, chunk, few, jobs, |_, some| {
            let callee = |e: &Expr| calls.and_then(|c| c.closure(e));
            let read = some.iter().map(|&d| self.read(d, &callee));
            read.collect::<Vec<_>>()
        });
        parts.into_iter().flatten().collect()
    }
}

/// Does `f` say that it throws?
pub(super) fn says_throws(p: &Program, f: &FnDef) -> bool {
    (f.throws).is_some_and(|t| !matches!(p.types.kind(t), TyKind::Never))
}

impl Solver<'_, '_> {
    /// What the bodies `of` have, in their order; `jobs`: how many threads may read.
    pub(super) fn read_all(
        &self,
        of: &[DefId],
        missed: &BTreeSet<DefId>,
        jobs: usize,
    ) -> Vec<Option<Had>> {
        let reader = Reader {
            p: self.p,
            views: &self.views,
            never_proxies: &self.never_proxies,
            loose_eq: self.loose_eq,
            arrays: self.traps.then_some(&self.viewed),
            records: &self.records,
            makers: self.makers,
            traps: self.traps,
            calm: &self.calm,
            missed,
        };
        let Some(known) = self.known else {
            return reader.all(of, None, jobs);
        };
        if let Some(all) = known.known.all() {
            return reader.all(of, Some(all.calls()), jobs);
        }
        // Not every function was looked through yet: each is when it is asked about, here.
        let callee = |e: &Expr| Closures::callee(&known, e);
        of.iter().map(|&d| reader.read(d, &callee)).collect()
    }
}
