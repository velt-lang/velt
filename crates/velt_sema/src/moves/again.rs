//! Loops and `try … finally`s inside others in the moves dataflow, walked once per state they are
//! reached in.
//!
//! A loop's body is walked until its state settles and then once more to report, and a `finally`
//! once per way into it ([`super::loops`], [`super::tries`]). So what is nested in one is reached
//! again and again, and each level would double the work. A walk that reports nothing only turns
//! the state it starts in into the state after it, and adds to the states in which the enclosing
//! loops and `try`s are left; both are remembered here and applied again when the statement is
//! reached in the same state. (The operands taken around a statement, `Moves::taken`, are the same
//! each time it is reached: they are those before it in the expression it stands in.)

use super::state::{join, Flow, State};
use super::tries::Exit;
use super::Moves;
use crate::hir::Stmt;

/// How many entry states of a statement are remembered: the last ones, since a loop around it
/// comes back with the state it settled on.
const KEPT: usize = 8;

/// What one silent walk of a statement did.
pub(super) struct Walked {
    entry: State,
    in_step: bool,
    /// How many variables were known to live in a cell: more of them change what a use does.
    boxed: usize,
    after: Flow,
    left: Left,
}

/// The states in which each enclosing loop (`break`, `continue`) and `try` (its exits, its
/// throws) is left.
#[derive(Clone, Default)]
struct Left {
    loops: Vec<(Flow, Flow)>,
    tries: Vec<(Vec<(Exit, Flow)>, Flow)>,
}

impl Moves<'_> {
    /// Checks `s` with `walk`, or, in a walk that reports nothing, applies what an earlier one
    /// from the same state did.
    pub(super) fn walked_once(
        &mut self,
        s: &Stmt,
        st: &mut Flow,
        walk: impl FnOnce(&mut Self, &mut Flow),
    ) {
        let entry = match st {
            Some(entry) if !self.report => entry.clone(),
            _ => return walk(self, st),
        };
        // A statement of the function being checked: it stays where it is meanwhile.
        let at = std::ptr::from_ref(s) as usize;
        let boxed = self.boxed.len();
        let known = self.walked.get(&at).and_then(|ws| {
            let same =
                |w: &&Walked| w.boxed == boxed && w.in_step == self.in_step && w.entry == entry;
            ws.iter().rev().find(same)
        });
        if let Some(w) = known {
            *st = w.after.clone();
            let left = w.left.clone();
            self.add_left(left);
            return;
        }
        let before = self.take_left();
        walk(self, st);
        let left = self.take_left();
        self.add_left(before);
        self.add_left(left.clone());
        if self.boxed.len() != boxed {
            return;
        }
        let ws = self.walked.entry(at).or_default();
        if ws.len() == KEPT {
            ws.remove(0);
        }
        ws.push(Walked {
            entry,
            in_step: self.in_step,
            boxed,
            after: st.clone(),
            left,
        });
    }

    fn take_left(&mut self) -> Left {
        Left {
            loops: (self.loops.iter_mut())
                .map(|l| (l.breaks.take(), l.conts.take()))
                .collect(),
            tries: (self.tries.iter_mut())
                .map(|t| (std::mem::take(&mut t.exits), t.thrown.take()))
                .collect(),
        }
    }

    fn add_left(&mut self, left: Left) {
        for (l, (breaks, conts)) in self.loops.iter_mut().zip(left.loops) {
            l.breaks = join(l.breaks.take(), breaks);
            l.conts = join(l.conts.take(), conts);
        }
        for (t, (exits, thrown)) in self.tries.iter_mut().zip(left.tries) {
            t.exits.extend(exits);
            t.thrown = join(t.thrown.take(), thrown);
        }
    }
}
