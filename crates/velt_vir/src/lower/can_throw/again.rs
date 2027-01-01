//! Does an edit leave all that is found of what can throw as it was (kept.rs)? It does where the bodies
//! whose code may be another have what they had: the errors, the calls that may throw, the functions made
//! values and the promises. Those alone are read then, in the program before and in this one, and
//! nothing is solved. A compiler with its checks on solves all the same, and compares.

use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_sema::hir::{Def, DefId, Program, TyId, TyTable};

use super::calm::Calm;
use super::promises::Walked;
use super::settlers::Makers;
use super::solve::{Node, Solver};
use super::traps::Makes;
use super::{scan, CanThrow, Closures, Source, Standing};
use crate::lower::known_calls::KnownCalls;
use crate::lower::record::Overview;
use crate::lower::whole::Whole;
use crate::lower::Cx;

/// What some bodies of a program have, and by what they were read.
#[derive(PartialEq)]
pub(in crate::lower) struct Reading {
    sources: Vec<(Node, Vec<Source>)>,
    walked: Vec<(Node, Walked)>,
    made: Vec<(TyId, DefId, Option<Vec<TyId>>)>,
    generated: Vec<(TyId, DefId)>,
    fixed: FxHashSet<DefId>,
    plain: FxHashSet<DefId>,
    by_name: FxHashSet<DefId>,
    closures: Vec<(DefId, TyId)>,
    raw: Vec<TyId>,
    makes: Makes,
    /// `asks_accessors`, `traps`, `proxies`.
    says: [bool; 3],
    views: scan::Views,
    never_proxies: FxHashSet<DefId>,
    loose_eq: Option<DefId>,
    makers: Makers,
}

impl Reading {
    /// Of the bodies `of` of `p`, of which `before` says what they call.
    fn of(
        p: &Program,
        types: &mut TyTable,
        known: Closures<'_>,
        standing: &Standing,
        before: &CanThrow,
        (of, missed): (&[DefId], &BTreeSet<DefId>),
    ) -> Reading {
        let mut s = Solver::new(p, types, standing, Some(known));
        s.shapes = before.shapes;
        s.calm.clone_from(&before.calm);
        s.trap_flags();
        let there = |d: &DefId| (d.0 as usize) < p.defs.len();
        s.read_bodies(of.iter().copied().filter(there), missed);
        let calm = |d: DefId| before.calm.get(d.0 as usize) == Some(&true);
        // Who calls one that throws nothing for anybody throws no more nor less than who doesn't.
        let nothing = |x: &Source| match x {
            Source::Fn(d, _) => calm(*d) || !before.otherwise(Node::Fn(*d)),
            Source::Inits(d, _) => calm(*d),
            _ => false,
        };
        for (_, found) in &mut s.sources {
            found.retain(|x| !nothing(x));
        }
        // (One that is calm makes no promise either. In a program with proxies any may reject.)
        let quiet = |x: &Source| matches!(x, Source::Fn(d, _) | Source::Inits(d, _) if calm(*d));
        match s.proxies {
            true => s.walked.clear(),
            false => (s.walked.iter_mut()).for_each(|(_, w)| w.calls.retain(|x| !quiet(x))),
        }
        let mut closures: Vec<(DefId, TyId)> =
            std::mem::take(&mut s.out.closures).into_iter().collect();
        closures.sort_unstable();
        Reading {
            sources: s.sources,
            walked: s.walked,
            made: s.made,
            generated: s.generated,
            fixed: s.fixed,
            plain: s.out.plain,
            by_name: s.out.by_name,
            closures,
            raw: s.out.raw,
            makes: s.makes,
            says: [s.asks_accessors, s.traps, s.proxies],
            views: s.views,
            never_proxies: s.never_proxies,
            loose_eq: s.loose_eq,
            makers: s.makers,
        }
    }
}

/// Have the two the same tables of methods and generated functions, and views of the same objects?
fn same_tables(was: &Program, is: &Program) -> bool {
    let impls = |p: &Program| p.impls.len();
    let (a, b) = (&was.object_views, &is.object_views);
    impls(was) == impls(is)
        && (was.impls.iter().zip(&is.impls))
            .all(|(a, b)| a.iface == b.iface && a.methods == b.methods)
        && was.generated == is.generated
        && (&a.pairs, &a.tested, a.anywhere) == (&b.pairs, &b.tested, b.anywhere)
        && was.generator_throw == is.generator_throw
        && was.any_held == is.any_held
}

impl Cx<'_> {
    /// What the bodies `of` of `p` have; `known` are its calls. `None` where what can throw wasn't solved.
    fn read_some(
        &mut self,
        p: Whole<'_>,
        known: &KnownCalls,
        of: &[DefId],
        o: Overview<'_>,
    ) -> Option<Reading> {
        let before: Rc<CanThrow> = self.can_throw.clone()?;
        let program = p.program(o);
        for d in of {
            if let Some(Def::Fn(f)) = program.defs.get(d.0 as usize) {
                known.look(p, f.span.file);
            }
        }
        let closures = Closures { known, hir: p };
        Some(Reading::of(
            program,
            &mut self.types,
            closures,
            &self.standing,
            &before,
            (of, &self.counted_missed),
        ))
    }

    /// What the bodies `again`, whose code an edit may have changed, had in `old`, the program before:
    /// asked before anything is made that of the program at hand.
    pub(in crate::lower) fn read_before(
        &mut self,
        old: Option<&Program>,
        again: &[DefId],
        o: Overview<'_>,
    ) -> Option<Reading> {
        let old = Whole::new(old?);
        let known = self.known_calls.clone().filter(|k| k.is_of(old))?;
        self.read_some(old, &known, again, o)
    }

    /// Have the bodies `again` what they had (`was`) in `old`, so that what can throw is what it was?
    pub(in crate::lower) fn reads_as_before(
        &mut self,
        (old, was): (Option<&Program>, Option<Reading>),
        again: &[DefId],
        o: Overview<'_>,
    ) -> bool {
        let (Some(old), Some(was), Some(before)) = (old, was, self.can_throw.clone()) else {
            return false;
        };
        let new = self.hir;
        // (A type more is a definition too, and what can throw is kept for each.)
        if !same_tables(old, new.program(o)) || old.defs.len() != new.program(o).defs.len() {
            return false;
        }
        // (They weren't read: what they have is nothing, as long as they have nothing now.)
        let calm = |d: &&DefId| before.calm.get(d.0 as usize) == Some(&true);
        let calm: Vec<DefId> = again.iter().filter(calm).copied().collect();
        let mut now = match calm.is_empty() {
            true => None,
            false => Calm::new(new.program(o), &self.counted_missed),
        };
        let still = |d: &DefId| {
            let of = match new.program(o).def(*d) {
                Def::Fn(_) => Node::Fn(*d),
                _ => Node::Inits(*d),
            };
            now.as_mut().is_some_and(|c| c.quiet(new.program(o), of))
        };
        if !calm.iter().all(still) {
            return false;
        }
        self.known_calls();
        let Some(known) = self.known_calls.clone() else {
            return false;
        };
        self.read_some(new, &known, again, o) == Some(was)
    }
}
