//! The trace glue is built last in a pass.
//!
//! What a function value, a class value or an interface value may hold is told by what the whole
//! program makes: the closures, and the tables of classes and implementations. The trace glue alone
//! reads that, in a program with the cycle collector and no weak maps. So it waits until every other
//! function is built, and knows all of it then: a pass that started from the right counted types is
//! the program, whatever closures the program has of its own.
//!
//! A question of the kind that code before it asks ([`Early`]) is asked again at the end: where the
//! answer is another one by then, the pass counts for its facts alone.

use std::cell::RefCell;

use velt_sema::hir::TyId;

use super::boxing::Boxing;
use super::glue::Glue;
use super::{Cx, Work};
use crate::vir::FuncId;

/// A question about what the program makes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Early {
    Refers(TyId),
    Hierarchy(TyId),
    Built(TyId),
}

#[derive(Clone, PartialEq, Debug)]
enum Said {
    Yes(bool),
    Classes(Vec<TyId>),
}

#[derive(Default)]
pub(super) struct Traces {
    /// Whether this pass may hold them.
    pub on: bool,
    /// Those asked for so far.
    pub held: Vec<(FuncId, Work)>,
    /// Every other function is built, with the tables and the closures' environments they need.
    pub last: bool,
    /// They are being built.
    started: bool,
    early: RefCell<rustc_hash::FxHashSet<Early>>,
    /// An answer changed.
    pub changed: Option<Early>,
}

impl Traces {
    pub(super) fn waits(&self) -> bool {
        !self.held.is_empty() && !self.last
    }

    pub(super) fn asks(&self, e: Early) {
        if self.on && !self.started {
            self.early.borrow_mut().insert(e);
        }
    }
}

fn traces(work: &Work) -> bool {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => traces(w),
        Work::EnvTrace(..) => true,
        Work::Glue(g, _) => matches!(
            g,
            Glue::Trace | Glue::TraceIn | Glue::ObjTrace | Glue::WeakBoxTrace
        ),
        _ => false,
    }
}

impl Cx<'_> {
    /// Does the trace glue wait in this program?
    pub(super) fn late_traces(&self) -> bool {
        self.traces.on && self.collects_cycles() && !self.weak_graph()
    }

    pub(super) fn holds_trace(&self, work: &Work) -> bool {
        !self.traces.started && traces(work) && self.late_traces()
    }

    /// Every other function is built: what they made is what the glue asks for.
    pub(super) fn start_traces(&mut self) {
        let early: Vec<Early> = self.traces.early.take().into_iter().collect();
        let said = |cx: &mut Self, e: Early| match e {
            Early::Refers(t) => Said::Yes(cx.refers(t)),
            Early::Hierarchy(t) => Said::Classes(cx.hierarchy_classes(None, t)),
            Early::Built(t) => Said::Yes(cx.class_built(None, t)),
        };
        self.traces.started = true;
        let before: Vec<Said> = early.iter().map(|&e| said(self, e)).collect();
        let mut now = self.boxing.clone();
        now.env_traced.set(self.closures_by_key());
        self.trace_tables(&mut now);
        self.boxing = now;
        self.refs = Default::default();
        for (e, was) in early.into_iter().zip(before) {
            if said(self, e) != was {
                self.traces.changed.get_or_insert(e);
            }
        }
        let held = std::mem::take(&mut self.traces.held);
        self.queue.extend(held);
    }

    /// `counted`, what the pass started from, with what the trace glue was built with: a difference of
    /// `next` in that alone asks for no pass.
    pub(super) fn with_traced(&self, counted: &mut Boxing, next: &Boxing) {
        if !self.late_traces() || self.traces.changed.is_some() {
            return;
        }
        let from = match self.traces.started {
            true => &self.boxing,
            false => next,
        };
        counted.env_traced.clone_from(&from.env_traced);
        counted.built_classes.clone_from(&from.built_classes);
        counted.iface_traced.clone_from(&from.iface_traced);
    }
}
