//! What the walk noted (`super::Casts`), by what it is asked for: each question is asked for every
//! cast, write and variable of the program, and a search of the lists for each would take the
//! square of a program that fills and casts many records.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};

use super::order::{Source, Var};
use super::{Casts, Holder};
use crate::hir::{DefId, LocalId};

/// Where a variable is used: the function, and the place in it.
pub(super) type Uses = Vec<(DefId, Span)>;

#[derive(Default)]
pub(super) struct Index {
    /// The writes to records, the first at each place (`Casts::calls`).
    pub(super) calls: FxHashMap<Span, usize>,
    /// Of the variables that hold records, by the first that held each (`Casts::root`): the uses of the
    /// record itself (`Casts::shared`), and those of its entries.
    pub(super) shared: FxHashMap<Var, Uses>,
    pub(super) entries: FxHashMap<Var, Uses>,
    /// Those given another value.
    pub(super) assigned: FxHashSet<Var>,
    pub(super) loops: FxHashMap<DefId, Vec<Span>>,
    /// The variables that hold each cast's result, and the casts a part of whose result is used.
    pub(super) kept: FxHashMap<Span, Vec<(DefId, LocalId)>>,
    pub(super) parts: FxHashSet<Span>,
    /// The literal each function returns, with the steps left (`Casts::literal`).
    pub(super) literals: RefCell<FxHashMap<(DefId, u32), Option<Source>>>,
    /// Does each function return a record nothing else has (`Casts::returns_new`)? `None`: being
    /// asked.
    pub(super) returns_new: RefCell<FxHashMap<DefId, Option<bool>>>,
}

impl Casts<'_, '_> {
    /// Fills [`Index`] once every body is read.
    pub(super) fn index(&mut self) {
        let mut by = Index::default();
        for (i, w) in self.calls.iter().enumerate() {
            by.calls.entry(w.at).or_insert(i);
        }
        for (list, of) in [
            (&self.shared, &mut by.shared),
            (&self.entries, &mut by.entries),
        ] {
            for &(v, f, at) in list {
                of.entry(self.root(v)).or_default().push((f, at));
            }
        }
        by.assigned = self.assigned.iter().map(|&v| self.var(v)).collect();
        // One that is given another record later was not only a name of the first.
        for (&name, &(_, at)) in &self.names {
            if let (true, Var::Local(f, _)) = (by.assigned.contains(&name), name) {
                by.shared.entry(self.root(name)).or_default().push((f, at));
            }
        }
        for &(f, at) in &self.loops {
            by.loops.entry(f).or_default().push(at);
        }
        for (&at, (c, _)) in &self.locals {
            by.kept.entry(c.at).or_default().push(at);
        }
        by.parts = (self.parts.iter())
            .filter_map(|p| match p {
                Holder::Cast(c) => Some(c.at),
                Holder::Local(f, l) => {
                    (self.locals.get(&self.declared((*f, *l)))).map(|(c, _)| c.at)
                }
                Holder::Global(d) => self.globals.get(d).map(|c| c.at),
            })
            .collect();
        self.held = !within(&self.dynamic, self.all.iter().map(|c| c.at).collect());
        self.by = by;
    }
}

/// Is each of `parts` within one of `spans`?
fn within(parts: &[Span], mut spans: Vec<Span>) -> bool {
    spans.sort_unstable_by_key(|s| (s.file, s.lo));
    // The furthest end of those that start no later.
    let mut ends: Vec<(FileId, u32, u32)> = Vec::with_capacity(spans.len());
    for s in spans {
        let end = match ends.last() {
            Some(&(file, _, hi)) if file == s.file => hi.max(s.hi),
            _ => s.hi,
        };
        ends.push((s.file, s.lo, end));
    }
    parts.iter().all(|p| {
        let after = ends.partition_point(|e| (e.0, e.1) <= (p.file, p.lo));
        let last = after.checked_sub(1).map(|i| ends[i]);
        last.is_some_and(|(file, _, hi)| file == p.file && p.hi <= hi)
    })
}
