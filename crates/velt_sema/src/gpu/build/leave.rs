//! `break` and `continue`. WGSL's leave the innermost loop or `switch`, or go on with the innermost
//! loop. One of an outer loop, `break rows`, sets a variable, leaves the inner one, and behind that
//! the variable is asked:
//!
//! ```text
//! for (…) {
//!   var leaves: bool = false;
//!   for (…) { … leaves = true; break; … }
//!   if (leaves) { break; }
//! ```

use velt_common::Span;

use super::{Builder, Target, R};
use crate::gpu::ir::{Expr, Lit, Place, Stmt, StmtKind, Ty, VarId};

/// `if (said) { break; }`, or with `continue`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Behind {
    said: VarId,
    is_continue: bool,
}

/// Is `s` such a statement?
pub(super) fn is_behind(s: &Stmt) -> bool {
    let leaves =
        |s: &[Stmt]| matches!(s, [s] if matches!(s.kind, StmtKind::Break | StmtKind::Continue));
    matches!(&s.kind, StmtKind::If(Expr::Var(_), then, els) if els.is_empty() && leaves(then))
}

impl Builder<'_, '_> {
    /// `break` or `continue`, of the loop or `switch` called `label`, or of the innermost.
    pub(super) fn leave(&mut self, label: Option<&str>, is_continue: bool, span: Span) -> R<()> {
        let targets = &self.f.targets;
        let here = |t: &Target| {
            let named = label.is_none_or(|l| t.label.as_deref() == Some(l));
            named && (t.is_loop || !is_continue)
        };
        let word = if is_continue { "continue" } else { "break" };
        let Some(k) = targets.iter().rposition(here) else {
            return Err(self.refuse(&format!("has a `{word}` that leaves no loop"), span));
        };
        if targets[k..].iter().any(|t| t.split) {
            return Err(self.leaves_split(word, span));
        }
        // The first one inside it that has to be left, too: a `switch` keeps no `continue`.
        let inside = (k + 1..targets.len()).find(|j| targets[*j].is_loop || !is_continue);
        self.f.targets[k].broken |= !is_continue;
        let Some(first) = inside else {
            self.emit(match is_continue {
                true => StmtKind::Continue,
                false => StmtKind::Break,
            });
            return Ok(());
        };
        let said = self.said(k, is_continue);
        for j in first..self.f.targets.len() {
            let t = &mut self.f.targets[j];
            t.broken = true;
            let behind = Behind {
                said,
                is_continue: is_continue && j == first,
            };
            if !t.behind.contains(&behind) {
                t.behind.push(behind);
            }
        }
        let yes = Expr::Lit(Lit::Bool(true));
        self.emit(StmtKind::Assign(Place::Var(said), None, yes));
        self.emit(StmtKind::Break);
        Ok(())
    }

    /// The variable that says that target `k` is left, or goes on.
    fn said(&mut self, k: usize, is_continue: bool) -> VarId {
        let t = &self.f.targets[k];
        let there = if is_continue { t.goes_on } else { t.leaves };
        if let Some(v) = there {
            return v;
        }
        let name = if is_continue { "goes_on" } else { "leaves" };
        let v = self.var(name, Ty::Bool, true, None);
        let t = &mut self.f.targets[k];
        match is_continue {
            true => t.goes_on = Some(v),
            false => t.leaves = Some(v),
        }
        v
    }

    /// The declarations of the variables that say so of `t`.
    fn declared(&self, t: &Target) -> Vec<Stmt> {
        let span = self.f.at.unwrap_or(Span::DUMMY);
        let no = || Some(Expr::Lit(Lit::Bool(false)));
        let of = t.leaves.into_iter().chain(t.goes_on);
        of.map(|v| StmtKind::Let(v, no()))
            .map(|kind| Stmt { kind, span })
            .collect()
    }

    /// Puts them before `body`, the turn of the loop `t`.
    pub(super) fn begin_turn(&self, t: &Target, body: &mut Vec<Stmt>) {
        body.splice(0..0, self.declared(t));
    }

    /// The same for the `switch` whose statements begin at `from`, which ends here.
    pub(super) fn end_switch(&mut self, from: usize) {
        let t = self.f.targets.pop().unwrap_or_default();
        let declared = self.declared(&t);
        self.f.out.splice(from..from, declared);
        self.behind(t);
    }

    /// What stands behind the loop or `switch` that was `t`.
    pub(super) fn behind(&mut self, t: Target) {
        let span = self.f.at.unwrap_or(Span::DUMMY);
        for b in t.behind {
            let kind = match b.is_continue {
                true => StmtKind::Continue,
                false => StmtKind::Break,
            };
            let then = vec![Stmt { kind, span }];
            self.emit(StmtKind::If(Expr::Var(b.said), then, vec![]));
        }
    }
}
