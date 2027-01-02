//! Loops in the moves dataflow: iterate silently to a fixpoint, then run one reporting pass.
//! `break` / `continue` states are collected per loop and joined at the exit / back edge.

use super::scopes::pat_indices;
use super::state::{join, Flow, State};
use super::Moves;
use crate::hir::{Block, Expr, ExprKind, Lit, Pat, Stmt, StmtKind};

pub(super) struct LoopFlow {
    label: Option<String>,
    pub(super) breaks: Flow,
    pub(super) conts: Flow,
    /// `Moves::open` blocks when the loop body started: a jump leaves the ones after.
    depth: usize,
}

/// The parts of a `While` / `ForOf` the dataflow needs.
struct LoopParts<'a> {
    label: Option<&'a String>,
    cond: Option<&'a Expr>,
    /// `while (true)`: the loop is only left by `break`.
    always: bool,
    /// `for...of` binding, (re)initialized at the top of every iteration.
    binding: Option<&'a Pat>,
    body: &'a Block,
    step: Option<&'a Expr>,
    /// The variables its `for (let …)` head declares.
    own: Vec<usize>,
}

impl Moves<'_> {
    pub(super) fn loop_stmt(&mut self, s: &Stmt, st: &mut Flow) {
        let head = self.heads.last().filter(|h| h.span == s.span);
        let own: Vec<usize> =
            head.map_or(vec![], |h| h.lets.iter().map(|l| l.0 as usize).collect());
        let parts = match &s.kind {
            StmtKind::While {
                label,
                cond,
                body,
                step,
            } => LoopParts {
                label: label.as_ref(),
                cond: Some(cond),
                always: matches!(cond.kind, ExprKind::Lit(Lit::Bool(true))),
                binding: None,
                body,
                step: step.as_deref(),
                own,
            },
            StmtKind::ForOf {
                label,
                binding,
                iter,
                body,
                ..
            } => {
                self.expr(iter, st);
                LoopParts {
                    label: label.as_ref(),
                    cond: None,
                    always: false,
                    binding: Some(binding),
                    body,
                    step: None,
                    own,
                }
            }
            _ => unreachable!("ICE: loop_stmt on a non-loop"),
        };
        self.next_iteration(&parts, st);
        let entry = st.take();
        let saved = self.report;
        self.report = false;
        let mut head = entry.clone();
        for _ in 0..256 {
            let (_, back) = self.loop_iter(&parts, head.clone());
            let next = join(entry.clone(), back);
            if next == head {
                break;
            }
            head = next;
        }
        self.report = saved;
        let (exit, _) = self.loop_iter(&parts, head);
        *st = exit;
    }

    /// The loop's own variables are new ones from here on, with the values the old ones have: a
    /// closure keeps the old ones, which nothing assigns any more but such a closure.
    fn next_iteration(&mut self, p: &LoopParts, st: &mut Flow) {
        let Some(s) = st else { return };
        for &i in &p.own {
            if self.watch_cell(s, i, false) {
                s.clear(i);
            }
            s.forget_captured(i);
        }
    }

    /// One pass over the loop from `head`; returns (state after the loop, state at the back edge).
    fn loop_iter(&mut self, p: &LoopParts, head: Flow) -> (Flow, Flow) {
        let entries = head.as_ref().map_or(0, State::entries);
        crate::check_work::add_move_loop_state(entries as u64);
        crate::check_work::add_move_pass();
        let mut s = head;
        if let Some(c) = p.cond {
            self.expr(c, &mut s);
        }
        let cond_exit = if p.always { None } else { s.clone() };
        if let Some(b) = p.binding {
            Self::init_pat(b, &mut s);
        }
        self.loops.push(LoopFlow {
            label: p.label.cloned(),
            breaks: None,
            conts: None,
            depth: self.open.len(),
        });
        let declared = p.binding.map(pat_indices).unwrap_or_default();
        self.scope(declared, &mut s, |m, s| m.block(p.body, s));
        let conts = self.loops.last_mut().expect("ICE: loop stack").conts.take();
        let mut s = join(s, conts);
        self.next_iteration(p, &mut s);
        if let Some(step) = p.step {
            self.expr(step, &mut s);
        }
        let lf = self.loops.pop().expect("ICE: loop stack");
        (join(cond_exit, lf.breaks), s)
    }

    /// `break` (`is_break`) or `continue` to the labelled / innermost loop, through the
    /// `finally`s in between (`super::tries`).
    pub(super) fn jump(&mut self, label: Option<&str>, is_break: bool, st: &mut Flow) {
        let target = match label {
            None => self.loops.len().checked_sub(1),
            Some(l) => self
                .loops
                .iter()
                .rposition(|lp| lp.label.as_deref() == Some(l)),
        };
        match target {
            Some(i) => {
                // The jump leaves the blocks opened inside the loop: closures held there are gone.
                if let Some(s) = st {
                    for block in &self.open[self.loops[i].depth..] {
                        block.iter().for_each(|l| s.drop_holder(*l));
                    }
                }
                self.leave_jump(i, is_break, st);
            }
            None => *st = None,
        }
    }

    /// Join `st` into loop `i`'s `break` or `continue` states.
    pub(super) fn jump_to(&mut self, i: usize, is_break: bool, st: &mut Flow) {
        if let Some(s) = st {
            self.forget_scopes(self.loops[i].depth, s);
        }
        let f = st.take();
        let lp = &mut self.loops[i];
        if is_break {
            lp.breaks = join(lp.breaks.take(), f);
        } else {
            lp.conts = join(lp.conts.take(), f);
        }
    }
}
