//! What a `for` loop's start value tells of its variable (#5591): `for (let p: N | null = h; p; p
//! = p.next)` starts with an `N`, so its condition is true the first time, but not once the
//! update gave `p` its next value. The facts hold in the loop only when they hold again where
//! it goes round: `for (let i: number | undefined = 0; i < n; i = i + 1)` keeps `i` a number.
//!
//! A loop whose start narrows a variable that it assigns is checked with the facts first. When
//! one is lost at the end of the update (what the body assigns and each `continue` included),
//! that check is undone and the loop checked without them, as a `while` loop is. Any other loop
//! is checked once.

use velt_common::Span;
use velt_syntax::ast;

use super::assigned::{assigned_in_expr, assigned_in_stmt, Assigned};
use super::expr::catch_kept::implies;
use super::locals::NarrowState;
use super::recheck::Mark;
use super::FnCx;
use crate::hir::{self, LocalId};

/// A `for` loop after its start.
#[derive(Clone, Copy)]
pub(super) struct ForLoop<'a> {
    pub cond: Option<&'a ast::Expr>,
    pub update: Option<&'a ast::Expr>,
    pub body: &'a ast::Block,
    pub label: Option<&'a ast::Ident>,
    pub span: Span,
}

/// Its checked parts.
pub(super) struct ForParts {
    pub label: Option<String>,
    pub cond: hir::Expr,
    pub body: hir::Block,
    pub step: Option<hir::Expr>,
}

impl FnCx<'_, '_> {
    /// Checks the condition, body and update of `lp`, with its start checked (module docs).
    pub(super) fn for_parts(&mut self, lp: ForLoop<'_>) -> ForParts {
        let start = self.narrow_state();
        let assigned = self.assigned_in_for(lp);
        let known: Vec<LocalId> = (assigned.iter().copied())
            .filter(|&l| !implies(&vec![], &start, l))
            .collect();
        if known.is_empty() {
            return self.for_parts_once(lp, None, false).0;
        }
        if !self.widened_loops.contains(&lp.span) {
            let mark = Mark::here(self.cx);
            let frames = self.trial_frames();
            let (parts, holds) = self.for_parts_once(lp, Some((&start, &known)), true);
            if holds {
                assigned.into_iter().for_each(|l| self.unnarrow(l));
                return parts;
            }
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
            // A loop around this one that is checked again doesn't try this one again.
            self.widened_loops.insert(lp.span);
        }
        known.into_iter().for_each(|l| self.unnarrow(l));
        let parts = self.for_parts_once(lp, None, true).0;
        assigned.into_iter().for_each(|l| self.unnarrow(l));
        parts
    }

    /// [`Self::for_parts`] with what is known now; with `kept` (the state at the start, and the
    /// locals to ask of), whether what it knows of them holds again where the loop goes round.
    /// `ends`: the update starts with what holds at the end of the body and at each `continue`
    /// (`if (!p) break;`), not only with the condition.
    fn for_parts_once(
        &mut self,
        lp: ForLoop<'_>,
        kept: Option<(&NarrowState, &[LocalId])>,
        ends: bool,
    ) -> (ForParts, bool) {
        let held: Vec<LocalId> = (kept.iter().flat_map(|k| k.1).copied())
            .filter(|&l| self.holds_assigned_member(l))
            .collect();
        let (when_true, _) = lp.cond.map(|c| self.narrowing(c)).unwrap_or_default();
        let cond = match lp.cond {
            Some(c) => self.cond(c),
            None => self.true_lit(lp.span),
        };
        self.enter_loop(lp.label, false);
        if let (true, Some(entry)) = (ends, self.f.loops.last_mut()) {
            entry.continue_states = Some(vec![]);
        }
        let (body, ended) = self.block_narrowed_ending(lp.body, &when_true);
        let mut entry = self.exit_loop();
        let label = entry.hir_label();
        // The states the update starts in: the body's end, and each `continue`.
        let mut rounds = entry.continue_states.take().unwrap_or_default();
        let after = self.narrow_state();
        if ends && !crate::flow::block_diverges(&body, &self.cx.ty) {
            ended.iter().for_each(|f| self.narrow(f));
            rounds.push(self.narrow_state());
            self.restore_narrowing(&after);
        }
        // A loop that never goes round keeps what its start says.
        let goes_round = !rounds.is_empty();
        self.push_scope();
        match ends {
            true if goes_round => {
                let mut rounds = rounds.into_iter();
                if let Some(first) = rounds.next() {
                    self.restore_narrowing(&first);
                }
                rounds.for_each(|st| self.meet_narrowing(&st));
            }
            // The condition still holds for what the body does not assign: `for (c = head; c;
            // c = c.next)`.
            _ => {
                when_true.iter().for_each(|f| self.narrow(f));
                for s in &lp.body.stmts {
                    self.unnarrow_assigned_in(s);
                    self.unnarrow_written_in(s);
                }
            }
        }
        let step = lp.update.map(|u| self.expr_stmt(u));
        let holds = kept.is_some_and(|(start, known)| {
            let end = self.narrow_state();
            // A union variable that holds a member assigned to it, no view of one, still does.
            let held = |l| !held.contains(&l) || self.holds_assigned_member(l);
            !goes_round || (known.iter()).all(|&l| implies(&end, start, l) && held(l))
        });
        self.pop_scope();
        if ends {
            self.restore_narrowing(&after);
        }
        let parts = ForParts {
            label,
            cond,
            body,
            step,
        };
        (parts, holds)
    }

    /// The locals (and the tokens of module variables) that `lp` assigns after its start.
    fn assigned_in_for(&mut self, lp: ForLoop<'_>) -> Vec<LocalId> {
        let mut names = Assigned::default();
        (lp.cond.into_iter().chain(lp.update)).for_each(|e| assigned_in_expr(e, &mut names));
        (lp.body.stmts.iter()).for_each(|s| assigned_in_stmt(s, &mut names));
        let mut out = vec![];
        for name in names.into_keys() {
            let scopes = self.f.scopes.iter().rev();
            out.extend(scopes.filter_map(|s| s.names.get(name).copied()).take(1));
            out.extend(self.global_tokens_named(name));
        }
        out
    }
}
