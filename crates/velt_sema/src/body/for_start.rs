//! `while` and C-style `for` loops after their start: the condition, body and update, checked
//! with what is known of the variables they assign (`loop_facts`). A `for` loop's start value
//! tells it too (#5591): `for (let p: N | null = h; p; p = p.next)` starts with an `N`, but `p` is
//! that only until the update gives it its next value; `for (let i: number | undefined = 0; i < n;
//! i++)` keeps `i` a number.

use velt_common::Span;
use velt_syntax::ast;

use super::loop_facts::{Checked, Entry, Known};
use super::narrow::Fact;
use super::FnCx;
use crate::hir;

/// A `for` loop after its start, or a `while` loop (without an update).
#[derive(Clone, Copy)]
pub(super) struct ForLoop<'a> {
    pub cond: Option<&'a ast::Expr>,
    pub update: Option<&'a ast::Expr>,
    pub body: &'a ast::Block,
    pub label: Option<&'a ast::Ident>,
    pub span: Span,
    /// The whole statement.
    pub stmt: &'a ast::Stmt,
}

/// Its checked parts.
pub(super) struct ForParts {
    pub label: Option<String>,
    pub cond: hir::Expr,
    pub body: hir::Block,
    pub step: Option<hir::Expr>,
    /// What holds after a `while` loop, which ends only where its condition is false.
    pub when_false: Vec<Fact>,
}

impl FnCx<'_, '_> {
    /// Checks the condition, body and update of `lp`, with its start checked (module docs).
    pub(super) fn for_parts(&mut self, lp: ForLoop<'_>) -> ForParts {
        let exprs = lp.cond.into_iter().chain(lp.update);
        let entry = self.loop_entry(lp.stmt, lp.body.stmts.iter(), exprs);
        if entry.known.is_empty() {
            return self.for_parts_once(lp, &entry, false).value;
        }
        self.keeping_known(&entry, lp.span, &mut |s, _| {
            s.for_parts_once(lp, &entry, true)
        })
    }

    /// [`Self::for_parts`] with what is known now. `ends`: the update starts with what holds at
    /// the end of the body and at each `continue` (`if (!p) break;`), not only with the
    /// condition, and the ways out are asked for.
    fn for_parts_once(&mut self, lp: ForLoop<'_>, entry: &Entry, ends: bool) -> Checked<ForParts> {
        let (when_true, when_false) = lp.cond.map(|c| self.narrowing(c)).unwrap_or_default();
        let cond = match lp.cond {
            Some(c) => self.cond(c),
            None => self.true_lit(lp.span),
        };
        let mut exits = vec![];
        if ends && !matches!(cond.kind, hir::ExprKind::Lit(hir::Lit::Bool(true))) {
            let tested = self.narrow_state();
            when_false.iter().for_each(|f| self.narrow(f));
            exits.push(self.narrow_state());
            self.restore_narrowing(&tested);
        }
        self.asks_exits = ends;
        self.enter_loop(lp.label, false);
        let (body, ended) = self.block_narrowed_ending(lp.body, &when_true);
        let mut loop_cx = self.exit_loop();
        let (label, has_break) = (loop_cx.hir_label(), loop_cx.has_break);
        exits.append(&mut loop_cx.break_states);
        // The states the update starts in: the body's end, and each `continue`.
        let rounds = loop_cx.continue_states.take().unwrap_or_default();
        let after = self.narrow_state();
        let falls = ends && !crate::flow::block_diverges(&body, &self.cx.ty);
        let round = match ends {
            true => self.round_state(rounds, falls.then_some(&ended)),
            false => None,
        };
        // A loop that never goes round keeps what its start says.
        let goes_round = round.is_some();
        self.push_scope();
        match &round {
            Some(st) => self.restore_narrowing(st),
            // The condition still holds for what the body does not assign: `for (c = head; c;
            // c = c.next)`.
            None => {
                when_true.iter().for_each(|f| self.narrow(f));
                for s in &lp.body.stmts {
                    self.unnarrow_assigned_in(s);
                    self.unnarrow_written_in(s);
                }
            }
        }
        let step = lp.update.map(|u| self.expr_stmt(u));
        let holds = match goes_round {
            true => self.still_known(entry),
            false => Known::Holds,
        };
        self.pop_scope();
        if ends {
            self.restore_narrowing(&after);
        }
        let value = ForParts {
            label,
            cond,
            body,
            step,
            when_false: if has_break { vec![] } else { when_false },
        };
        Checked {
            value,
            holds,
            exits,
        }
    }
}
