//! What is known of a variable that a loop assigns (#5398). As in TypeScript, `let h: string |
//! null` narrowed to `string` before a loop is a `string` in it when every value the loop gives it
//! is one: what held before the loop holds again wherever it goes round (the end of the body and
//! each `continue`).
//!
//! A loop that assigns a narrowed variable is checked with what is known first. When a part of
//! that is lost where the loop goes round, the check is undone and the loop checked without it.
//! Any other loop is checked once. After the loop holds what every way out of it knows: the
//! condition being false, and each `break`.

use velt_common::Span;
use velt_syntax::ast;

use super::assigned::{assigned_in_expr, assigned_in_stmt, Assigned};
use super::cast_narrowed::tested;
use super::expr::catch_kept::implies;
use super::locals::{folded, NarrowState};
use super::narrow::Fact;
use super::recheck::Mark;
use super::FnCx;
use crate::hir::{LocalId, Nothing};

/// An enclosing loop or `switch` (a `break` target).
#[derive(Clone)]
pub(crate) struct LoopCx {
    pub label: Option<String>,
    pub has_continue: bool,
    /// A `switch` (`break` exits it; `continue` skips it and targets the loop around it).
    pub is_switch: bool,
    /// Some `break` targets this entry.
    pub has_break: bool,
    /// A `continue` from inside a `switch` targets this loop: its HIR loop needs a label.
    pub needs_label: bool,
    /// Label given to the HIR loop when the source has none but one is needed.
    pub synth_label: String,
    /// The number of scopes open where the entry starts.
    pub depth: usize,
    /// What is known at each `break` out of a `switch` (`case_bodies`) or a loop that is asked.
    pub break_states: Vec<NarrowState>,
    /// What is known at each `continue` of the loop, where that is asked (`loop_facts`).
    pub continue_states: Option<Vec<NarrowState>>,
}

impl LoopCx {
    /// The label of the HIR loop built for this entry.
    pub fn hir_label(&self) -> Option<String> {
        match &self.label {
            Some(l) => Some(l.clone()),
            None if self.needs_label || self.is_switch => Some(self.synth_label.clone()),
            None => None,
        }
    }
}

/// What was known where a loop went round and where it was left early.
#[derive(Clone, Default)]
pub(crate) struct LoopExits {
    pub rounds: Vec<NarrowState>,
    pub breaks: Vec<NarrowState>,
}

impl LoopExits {
    /// The states in the outermost `depth` scopes (`locals::folded`).
    pub(super) fn folded(self, depth: usize) -> Self {
        let fold =
            |states: Vec<NarrowState>| (states.into_iter()).map(|st| folded(st, depth)).collect();
        LoopExits {
            rounds: fold(self.rounds),
            breaks: fold(self.breaks),
        }
    }
}

/// The variables a loop assigns, and what is known of them before it.
pub(super) struct Entry {
    pub state: NarrowState,
    pub assigned: Vec<LocalId>,
    /// Those of them something is known of.
    pub known: Vec<LocalId>,
    /// Those of `known` that hold the union member assigned to them.
    held: Vec<LocalId>,
}

/// Does what was known before a loop hold where it goes round?
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Known {
    /// All of it.
    Holds,
    /// All of it, but a union variable that held a member assigned to it (no view of one,
    /// `crate::union_views`) may hold another value of that member's type.
    Unheld,
    Lost,
}

/// A checked loop: `holds`: what was known before it holds wherever it goes round; `exits`: what
/// is known at each way out of it.
pub(super) struct Checked<T> {
    pub value: T,
    pub holds: Known,
    pub exits: Vec<NarrowState>,
}

impl FnCx<'_, '_> {
    /// What is known before the loop `lp`, of the statements `stmts` and the expressions `exprs`
    /// (its condition and update): of the variables it assigns and the field paths it writes. What is known of a field of a variable it assigns is dropped: the
    /// path names a field of the old object.
    pub(super) fn loop_entry<'a>(
        &mut self,
        lp: &ast::Stmt,
        stmts: impl Iterator<Item = &'a ast::Stmt>,
        exprs: impl Iterator<Item = &'a ast::Expr>,
    ) -> Entry {
        let mut names = Assigned::default();
        let mut finally = false;
        for s in stmts {
            assigned_in_stmt(s, &mut names);
            finally |= super::switch::has_finally(s);
        }
        exprs.for_each(|e| assigned_in_expr(e, &mut names));
        let mut assigned = vec![];
        for name in names.into_keys() {
            let scopes = self.f.scopes.iter().rev();
            assigned.extend(scopes.filter_map(|s| s.names.get(name).copied()).take(1));
            assigned.extend(self.global_tokens_named(name));
        }
        for l in assigned.clone() {
            (self.field_tokens_of(l).into_iter()).for_each(|t| self.unnarrow_assigned(t));
        }
        assigned.extend(self.tokens_written_in(lp));
        // A `finally` may change a variable after the jump out of its `try` was seen.
        if finally {
            assigned.iter().for_each(|&l| self.unnarrow(l));
        }
        // One a call may clear (`this.v`) reads as it is in the loop where a `null` will do, as
        // after a cast was assigned to it: a method the loop called may have cleared it.
        for &l in &assigned {
            if self.may_be_cleared(l) {
                (self.f.scopes.iter_mut()).for_each(|s| s.narrowed.retain(|x| *x != tested(l)));
            }
        }
        let state = self.narrow_state();
        let known: Vec<LocalId> = (assigned.iter().copied())
            .filter(|&l| !implies(&vec![], &state, l))
            .collect();
        let held = (known.iter().copied())
            .filter(|&l| self.holds_assigned_member(l))
            .collect();
        Entry {
            state,
            assigned,
            known,
            held,
        }
    }

    /// Does what `entry` knows hold in the state now?
    pub(super) fn still_known(&self, entry: &Entry) -> Known {
        let now = self.narrow_state();
        let held = |l| !entry.held.contains(l) || self.holds_assigned_member(*l);
        match entry.known.iter().all(|&l| implies(&now, &entry.state, l)) {
            true if entry.known.iter().all(held) => Known::Holds,
            true => Known::Unheld,
            false => Known::Lost,
        }
    }

    /// Checks the loop at `span` with `check`, which is told whether what `entry` knows is kept
    /// (module docs). After it holds what is known at every way out.
    pub(super) fn keeping_known<T>(
        &mut self,
        entry: &Entry,
        span: Span,
        check: &mut dyn FnMut(&mut Self, bool) -> Checked<T>,
    ) -> T {
        let first = match entry.known.is_empty() || self.widened_loops.contains(&span) {
            true => None,
            false => {
                let first = self.try_known(entry, check);
                if first.is_none() {
                    // A loop around this one that is checked again doesn't try this one again.
                    self.widened_loops.insert(span);
                }
                first
            }
        };
        let c = match first {
            Some(c) => c,
            None => {
                entry.assigned.iter().for_each(|&l| self.unnarrow(l));
                check(self, false)
            }
        };
        self.known_after(entry, c.exits);
        c.value
    }

    /// [`Self::keeping_known`]'s check with what `entry` knows; undone, and `None`, when that is
    /// lost.
    fn try_known<T>(
        &mut self,
        entry: &Entry,
        check: &mut dyn FnMut(&mut Self, bool) -> Checked<T>,
    ) -> Option<Checked<T>> {
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let c = check(self, true);
        if c.holds == Known::Holds {
            return Some(c);
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        (self.asks_exits, self.loop_exits) = (false, None);
        if c.holds == Known::Lost {
            return None;
        }
        let frames = self.trial_frames();
        // The variables are read in the loop as if a test had narrowed them.
        for s in &mut self.f.scopes {
            s.held.retain(|l| !entry.known.contains(l));
        }
        let c = check(self, true);
        if c.holds != Known::Lost {
            return Some(c);
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        (self.asks_exits, self.loop_exits) = (false, None);
        None
    }

    /// What every one of `exits` knows of the variables the loop assigned holds from here on.
    fn known_after(&mut self, entry: &Entry, exits: Vec<NarrowState>) {
        let after = self.narrow_state();
        let mut facts = vec![];
        let mut exits = exits.into_iter();
        if let Some(first) = exits.next() {
            self.restore_narrowing(&first);
            exits.for_each(|st| self.meet_narrowing(&st));
            let st = self.narrow_state();
            (entry.assigned.iter()).for_each(|&l| facts_of(&st, l, &mut facts));
            self.restore_narrowing(&after);
        }
        entry
            .assigned
            .iter()
            .for_each(|&l| self.unnarrow_assigned(l));
        facts.iter().for_each(|f| self.narrow(f));
    }

    /// The state where a loop whose body ended goes round: what every way there knows (`ended`:
    /// what the end of the body knows, if it is reached). `None`: it never goes round.
    pub(super) fn round_state(
        &mut self,
        mut rounds: Vec<NarrowState>,
        ended: Option<&[Fact]>,
    ) -> Option<NarrowState> {
        let after = self.narrow_state();
        if let Some(ended) = ended {
            ended.iter().for_each(|f| self.narrow(f));
            rounds.push(self.narrow_state());
        }
        let mut rounds = rounds.into_iter();
        let first = rounds.next()?;
        self.restore_narrowing(&first);
        rounds.for_each(|st| self.meet_narrowing(&st));
        let st = self.narrow_state();
        self.restore_narrowing(&after);
        Some(st)
    }
}

/// What `st` knows of `l`.
fn facts_of(st: &NarrowState, l: LocalId, out: &mut Vec<Fact>) {
    for (non_null, members, classes, excluded) in st {
        out.extend((non_null.iter().filter(|x| **x == l)).map(|_| {
            match non_null.contains(&tested(l)) {
                true => Fact::NonNull(l),
                false => Fact::Excludes(l, Nothing::Both),
            }
        }));
        out.extend(
            (members.iter().filter(|f| f.0 == l)).map(|(_, vs)| Fact::Members(l, vs.clone())),
        );
        out.extend((classes.iter().filter(|f| f.0 == l)).map(|(_, t)| Fact::Class(l, *t)));
        out.extend((excluded.iter().filter(|f| f.0 == l)).map(|(_, n)| Fact::Excludes(l, *n)));
    }
}
