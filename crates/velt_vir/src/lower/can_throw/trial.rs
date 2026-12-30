//! Trial (#8084), measuring only: which reads of possible views a `try` may stand above.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{Def, DefId, TyId};

use super::solve::{Node, Solver};
use super::types::fill;
use super::{may_throw, Source};

/// `VELT_TRIAL_VIEWS=try`: [`Solver::reads_below_a_try`].
pub(super) fn narrow() -> bool {
    std::env::var_os("VELT_TRIAL_VIEWS").is_some_and(|v| v == "try")
}

/// What may throw in a `try`, and the reads of arrays that may be views, by who reads.
#[derive(Default)]
pub(super) struct Below {
    pub under: Vec<Source>,
    pub reads: Vec<(TyId, Node)>,
}

impl Solver<'_, '_> {
    pub(super) fn trial_fields(&self) -> bool {
        !std::env::var_os("VELT_TRIAL_VIEWS").is_some_and(|v| v == "arrays" || v == "try")
    }

    /// Trial for #8084: a read of what may be a view may throw the error of its conversion.
    pub(super) fn trial(&self) -> bool {
        let views = !self.p.object_views.pairs.is_empty()
            || !self.viewed.is_empty()
            || !self.records.is_empty();
        views && std::env::var_os("VELT_TRIAL_VIEWS").is_some()
    }

    /// Trial (#8084): a read of an array that may be a view throws where a `try` may stand above it.
    pub(super) fn reads_below_a_try(&mut self) {
        if !narrow() {
            return;
        }
        let mut todo: Vec<Node> = (self.p.defs.iter().enumerate())
            .filter(|(_, d)| matches!(d, Def::Fn(f) if f.is_async || f.is_generator))
            .flat_map(|(i, _)| {
                let d = DefId(i as u32);
                [Node::Body(d), Node::Steps(d), Node::Fn(d)]
            })
            .collect();
        for s in std::mem::take(&mut self.below.under) {
            match &s {
                Source::Fn(d, _) | Source::Known(d) => todo.push(Node::Fn(*d)),
                Source::Body(d) => todo.push(Node::Body(*d)),
                Source::Getter => todo.push(Node::Getter),
                Source::Text => todo.push(Node::Text),
                Source::Slot(d, s) => todo.push(Node::Slot(*d, *s)),
                Source::Inits(d, _) => todo.push(Node::Inits(*d)),
                Source::Steps(d, _) => todo.push(Node::Steps(*d)),
                _ => {}
            }
            for t in self.values_of(&s) {
                if may_throw(self.types, t) {
                    let t = fill(self.types, t, &vec![]);
                    self.value(t, 0);
                    todo.push(Node::Value(t));
                }
            }
        }
        let mut below: FxHashMap<Node, Vec<Node>> = FxHashMap::default();
        for (from, tos) in &self.then {
            for to in tos {
                below.entry(*to).or_default().push(*from);
            }
        }
        for (t, n) in &self.below.reads {
            below.entry(*n).or_default().push(Node::Value(*t));
        }
        let mut reached: FxHashSet<Node> = FxHashSet::default();
        while let Some(n) = todo.pop() {
            if reached.insert(n) {
                todo.extend(below.get(&n).into_iter().flatten().copied());
            }
        }
        let reads = std::mem::take(&mut self.below.reads);
        let (all, kept) = (
            reads.len(),
            reads.iter().filter(|(_, n)| reached.contains(n)).count(),
        );
        eprintln!(
            "trial: {kept} of {all} reads of possible views are below a try; {} nodes",
            reached.len()
        );
        for (t, n) in reads {
            if reached.contains(&n) {
                self.edge(Node::Value(t), n);
            }
        }
    }
}
