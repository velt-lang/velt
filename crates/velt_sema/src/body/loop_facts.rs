//! What is known of a variable that a loop assigns (#5398). As in TypeScript, `let h: string |
//! null` narrowed to `string` before a loop is a `string` in it when every value the loop gives it
//! is one: what held before the loop holds again wherever it goes round (the end of the body and
//! each `continue`).
//!
//! A loop that assigns a narrowed variable is checked with what is known first. When what is known
//! of some variables is lost where the loop goes round, the check is undone and the loop checked
//! with what is known of the others (`while (p) { n++; p = p.next; }` keeps `n`), a few times at
//! most ([`TRIES`]), then without any. Any other loop is checked once. After the loop holds what every way out of it knows: the
//! condition being false, and each `break`.

use velt_common::Span;
use velt_syntax::ast;

use super::assigned::{assigned_in_expr, assigned_in_stmt, Assigned};
use super::cast_narrowed::tested;
use super::expr::catch_kept::implies;
use super::locals::NarrowState;
use super::meet_narrowing::folded;
use super::narrow::Fact;
use super::recheck::Mark;
use super::FnCx;
use crate::hir::{LocalId, Nothing};

/// What a `for await` over a sync source keeps of how it is left (`for_await::turns`).
#[derive(Clone, Copy)]
pub(crate) struct Turns {
    /// Its body as written: a `break` or `continue` in it is the program's.
    pub body: Span,
    /// Set by a `break` that leaves the loop.
    pub left: LocalId,
    /// Set while the body runs, where that is asked: not while the source gives its next value.
    pub inside: Option<LocalId>,
}

/// An enclosing loop or `switch` (a `break` target).
#[derive(Clone)]
pub(crate) struct LoopCx {
    pub label: Option<String>,
    pub has_continue: bool,
    /// Of a `for await` over a sync source.
    pub turns: Option<Turns>,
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
    /// The states in the outermost `depth` scopes (`meet_narrowing::folded`).
    pub(super) fn folded(self, depth: usize) -> Self {
        let fold =
            |states: Vec<NarrowState>| (states.into_iter()).map(|st| folded(st, depth)).collect();
        LoopExits {
            rounds: fold(self.rounds),
            breaks: fold(self.breaks),
        }
    }
}

/// How often a loop is checked with what is known of fewer variables each time, before it is
/// checked with nothing known.
const TRIES: usize = 4;

/// The variables a loop assigns, and what is known of them before it.
pub(super) struct Entry {
    pub state: NarrowState,
    pub assigned: Vec<LocalId>,
    /// Those of them something is known of.
    pub known: Vec<LocalId>,
    /// Those of `known` that hold the union member assigned to them.
    held: Vec<LocalId>,
}

/// What of the facts known before a loop holds where it goes round.
#[derive(Default)]
pub(super) struct Kept {
    /// The variables some of whose facts are lost there.
    pub lost: Vec<LocalId>,
    /// Some union variable that held a member assigned to it (no view of one,
    /// `crate::union_views`) may hold another value of that member's type.
    pub unheld: bool,
}

impl Kept {
    /// What holds both here and there.
    pub(super) fn and(mut self, other: Kept) -> Kept {
        self.lost.extend(other.lost);
        self.unheld |= other.unheld;
        self
    }
}

/// A checked loop: `kept`: what was known before it that holds wherever it goes round; `exits`:
/// what is known at each way out of it.
pub(super) struct Checked<T> {
    pub value: T,
    pub kept: Kept,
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

    /// What `entry` knows that holds in the state now.
    pub(super) fn still_known(&self, entry: &Entry) -> Kept {
        let now = self.narrow_state();
        let lost = (entry.known.iter().copied()).filter(|&l| !implies(&now, &entry.state, l));
        Kept {
            lost: lost.collect(),
            unheld: entry.held.iter().any(|&l| !self.holds_assigned_member(l)),
        }
    }

    /// Checks the loop at `span` with `check`, which is given what is known before it, and whether
    /// that is kept in it (module docs). After it holds what is known at every way out.
    pub(super) fn keeping_known<T>(
        &mut self,
        mut entry: Entry,
        span: Span,
        check: &mut dyn FnMut(&mut Self, &Entry, bool) -> Checked<T>,
    ) -> T {
        // A loop around this one that is checked again starts this one with what it ended with.
        let dropped = self.widened_loops.get(&span).cloned().unwrap_or_default();
        let lost: Vec<LocalId> = (entry.known.iter().copied())
            .filter(|&l| dropped.contains(&self.fact_path(l)))
            .collect();
        self.drop_known(&mut entry, &lost);
        let mut first = None;
        for tried in 1..=TRIES {
            if entry.known.is_empty() {
                break;
            }
            let lost = match self.try_known(&entry, check) {
                Ok(c) => {
                    first = Some(c);
                    break;
                }
                Err(_) if tried == TRIES => entry.known.clone(),
                Err(lost) => lost,
            };
            let paths: Vec<String> = lost.iter().map(|&l| self.fact_path(l)).collect();
            self.widened_loops.entry(span).or_default().extend(paths);
            self.drop_known(&mut entry, &lost);
        }
        let c = match first {
            Some(c) => c,
            None => {
                entry.assigned.iter().for_each(|&l| self.unnarrow(l));
                check(self, &entry, false)
            }
        };
        self.known_after(&entry, c.exits);
        c.value
    }

    /// Nothing is known of `lost` before the loop of `entry` any more.
    fn drop_known(&mut self, entry: &mut Entry, lost: &[LocalId]) {
        if lost.is_empty() {
            return;
        }
        lost.iter().for_each(|&l| self.unnarrow(l));
        entry.state = self.narrow_state();
        entry.known.retain(|l| !lost.contains(l));
        entry.held.retain(|l| !lost.contains(l));
    }

    /// The name of variable or field path `l` (`p`, `this.v`), the same in each check of a loop.
    fn fact_path(&self, l: LocalId) -> String {
        match self.token_path(l) {
            Some((root, path)) => format!("{}.{}", self.fact_path(root), path.join(".")),
            None => match self.f.global_tokens.iter().find(|t| t.token == l) {
                Some(t) => format!("::{}", t.name),
                None => self.f.locals[l.0 as usize].name.clone(),
            },
        }
    }

    /// [`Self::keeping_known`]'s check with what `entry` knows; undone, with the variables whose
    /// facts are lost, when some are.
    fn try_known<T>(
        &mut self,
        entry: &Entry,
        check: &mut dyn FnMut(&mut Self, &Entry, bool) -> Checked<T>,
    ) -> Result<Checked<T>, Vec<LocalId>> {
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let c = check(self, entry, true);
        if c.kept.lost.is_empty() && !c.kept.unheld {
            return Ok(c);
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        (self.asks_exits, self.loop_exits) = (false, None);
        if !c.kept.lost.is_empty() {
            return Err(c.kept.lost);
        }
        let frames = self.trial_frames();
        // The variables are read in the loop as if a test had narrowed them.
        for s in &mut self.f.scopes {
            s.held.retain(|l| !entry.known.contains(l));
        }
        let c = check(self, entry, true);
        if c.kept.lost.is_empty() {
            return Ok(c);
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        (self.asks_exits, self.loop_exits) = (false, None);
        Err(c.kept.lost)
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
        out.extend((classes.iter().filter(|f| f.0 == l)).map(|(_, k)| k.fact(l)));
        out.extend((excluded.iter().filter(|f| f.0 == l)).map(|(_, x)| x.fact(l)));
    }
}
