//! The trace glue is built last in a pass.
//!
//! What a function value, a class value or an interface value may hold is told by what the whole
//! program makes: the closures, and the tables of classes and implementations. The trace glue alone
//! reads that, in a program with the cycle collector and no weak maps. So it waits until every other
//! function is built, and knows all of it then: a pass that started from the right counted types is
//! the program, whatever closures the program has of its own. What building the glue makes itself (the
//! converters of an object's view are closures) has it built again, in the same pass.
//!
//! Other code asks questions of the kind too ([`Early`]). They are asked again at the end: where the
//! answer is another one by then, the pass counts for its facts alone.

use std::cell::RefCell;

use rustc_hash::FxHashSet;
use velt_sema::hir::TyId;

use crate::lower::boxing::Boxing;
use crate::lower::glue::Glue;
use crate::lower::{Cx, Work};
#[cfg(test)]
use crate::lower::{CYCLE_EDGES, WALK_ANSWERS};
use crate::vir::FuncId;

/// A question about what the program makes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(in crate::lower) enum Early {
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
pub(in crate::lower) struct Traces {
    /// Whether this pass may hold them.
    pub on: bool,
    /// Those asked for so far, once they are being built those built.
    glue: Vec<(FuncId, Work)>,
    ids: FxHashSet<FuncId>,
    /// Every other function is built, with the tables and the closures' environments they need.
    pub last: bool,
    /// They are being built.
    started: bool,
    /// The pass keeps what it started from: a pass before it found that, or the glue makes some of it
    /// itself ([`Traces::made`]). Else it is the last build's, and the program may have less by now.
    pub keeps: bool,
    /// Building the glue made something it looks through.
    pub made: bool,
    /// What there was to look through before the glue was built.
    before: Option<Boxing>,
    /// The counted types before each time that more was known.
    rounds: Vec<Boxing>,
    /// What other functions asked, and in which of the `rounds`.
    early: RefCell<FxHashSet<(usize, Early)>>,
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
            Glue::Trace | Glue::TraceIn | Glue::ObjTrace | Glue::WeakBoxTrace | Glue::FnBoxTrace
        ),
        _ => false,
    }
}

impl Cx<'_> {
    /// Does the trace glue wait in this program?
    fn late_traces(&self) -> bool {
        self.traces.on && self.collects_cycles() && !self.weak_graph()
    }

    /// Is the glue still to be built, now that the rest is? Also where none was asked for: what the
    /// others were told is compared from there on.
    pub(in crate::lower) fn traces_wait(&self) -> bool {
        !self.traces.started && self.late_traces()
    }

    /// `e` is asked, by the trace glue or by a function the answer may come too early for.
    pub(in crate::lower) fn asks_early(&self, e: Early) {
        let glue = |f: FuncId| self.traces.ids.contains(&f);
        if self.traces.on && !self.cur_func.is_some_and(glue) {
            let round = self.traces.rounds.len();
            self.traces.early.borrow_mut().insert((round, e));
        }
    }

    /// Is `work` trace glue, to be built later?
    pub(in crate::lower) fn holds_trace(&mut self, f: FuncId, work: &Work) -> bool {
        if !traces(work) || !self.late_traces() {
            return false;
        }
        if self.traces.ids.insert(f) {
            self.traces.glue.push((f, work.clone()));
        }
        !self.traces.started
    }

    /// Every other function is built: what they made is what the glue asks for.
    pub(in crate::lower) fn start_traces(&mut self) {
        self.traces.started = true;
        let mut before = self.boxing.clone();
        self.trace_facts(&mut before);
        self.traces.before = Some(before);
        self.learn_traced();
        self.queue.extend(self.traces.glue.iter().cloned());
    }

    /// Builds the trace glue again where building it made something it looks through. Did it?
    pub(in crate::lower) fn traces_again(&mut self) -> bool {
        if !self.traces.started || !self.learn_traced() {
            return false;
        }
        for (f, work) in self.traces.glue.clone() {
            self.lower_again(f, &work);
        }
        true
    }

    /// Takes what the pass has made so far for what the glue asks about. Is it new?
    fn learn_traced(&mut self) -> bool {
        let mut now = self.boxing.clone();
        self.trace_facts(&mut now);
        if self.traces.keeps {
            now.add_traced(&self.boxing);
        }
        if now == self.boxing {
            return false;
        }
        let before = std::mem::replace(&mut self.boxing, now);
        self.traces.rounds.push(before);
        self.refs = Default::default();
        true
    }

    /// Puts what the trace glue was built with into `counted`, what the pass started from: a difference
    /// of `next` in that alone asks for no pass. Not where another function asked too early: gives a
    /// question of one whose answer is another by now.
    pub(in crate::lower) fn with_traced(
        &mut self,
        counted: &mut Boxing,
        next: &Boxing,
    ) -> Option<Early> {
        if !self.late_traces() {
            return None;
        }
        let before = self.traces.before.take();
        self.traces.made = before.is_some_and(|b| {
            b.env_traced != next.env_traced
                || b.built_classes != next.built_classes
                || b.iface_traced != next.iface_traced
        });
        if let Some(e) = self.asked_too_early() {
            return Some(e);
        }
        counted.env_traced.clone_from(&self.boxing.env_traced);
        counted
            .closures_traced
            .clone_from(&self.boxing.closures_traced);
        counted.built_classes.clone_from(&self.boxing.built_classes);
        counted.iface_traced.clone_from(&self.boxing.iface_traced);
        None
    }

    fn asked_too_early(&mut self) -> Option<Early> {
        let rounds = std::mem::take(&mut self.traces.rounds);
        let mut early: Vec<(usize, Early)> = self.traces.early.take().into_iter().collect();
        early.sort_unstable();
        let last = self.boxing.clone();
        // The tests count what a pass asks for its code, which this is no part of.
        #[cfg(test)]
        let counts = (WALK_ANSWERS.take(), CYCLE_EDGES.take());
        let mut changed = None;
        for (i, round) in rounds.into_iter().enumerate() {
            let asked: Vec<Early> = (early.iter()).filter(|e| e.0 == i).map(|e| e.1).collect();
            let was = self.answers_with(round, &asked);
            let is = self.answers_with(last.clone(), &asked);
            let other = asked
                .iter()
                .zip(was.iter().zip(&is))
                .find(|(_, (was, is))| was != is);
            changed = changed.or(other.map(|(e, _)| *e));
        }
        #[cfg(test)]
        {
            WALK_ANSWERS.set(counts.0);
            CYCLE_EDGES.set(counts.1);
        }
        changed
    }

    fn answers_with(&mut self, counted: Boxing, asked: &[Early]) -> Vec<Said> {
        self.boxing = counted;
        self.refs = Default::default();
        let answer = |e: &Early| match *e {
            Early::Refers(t) => Said::Yes(self.refers(t)),
            Early::Hierarchy(t) => Said::Classes(self.hierarchy_classes(None, t)),
            Early::Built(t) => Said::Yes(self.class_built(None, t)),
        };
        asked.iter().map(answer).collect()
    }
}
