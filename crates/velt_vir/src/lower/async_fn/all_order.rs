//! Which rejection an inline `Promise.all` (all.rs) takes where two of its inputs reject at once
//! (#6412). An input it runs itself (a call written in the literal) ends in its own poll; one that
//! something else reads too ran before, and is pending for the `all` until the entry its settling
//! queued. In Node both reactions are queued when their input rejects, so that one's comes first:
//! the `all` goes on waiting, for that entry (std/lang/hooks/sched_all_order.velt).

use velt_sema::hir;

use super::all::Child;
use super::all_early::Elem;
use crate::lower::job::Job;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, BlockId, Local, Operand, Place, Rvalue, Ty};

/// Where an element's promise may run.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Runs {
    /// In the `all`'s polls alone: a call of an async function.
    Here,
    /// There, or elsewhere before.
    Either,
    /// There, or elsewhere before; converted to a wider type for this `all`, its own can reject.
    Wrapped,
    /// Neither says which came first: a builtin's, a race, one converted from a promise that can't
    /// reject.
    Unknown,
}

impl FnLower<'_, '_> {
    /// Where the promise of element `e`, of kind `kind`, may run.
    pub(super) fn runs(&mut self, e: &hir::Expr, kind: Elem) -> Runs {
        match kind {
            Elem::Fresh => Runs::Here,
            Elem::Race | Elem::Builtin => Runs::Unknown,
            Elem::Call | Elem::Held if self.is_widened(e) => {
                let hir::ExprKind::Call { args, .. } = &e.kind else {
                    return Runs::Unknown;
                };
                let from = self.sub(args[0].ty);
                match self.cx.promise_error(from) {
                    Some(_) => Runs::Wrapped,
                    None => Runs::Unknown,
                }
            }
            Elem::Call | Elem::Held => Runs::Either,
        }
    }

    /// The inputs whose rejection may come before that of input `i`, found in this poll, each with
    /// whether it is converted. (One that `fulfills` surely has none.)
    pub(super) fn behind(&self, i: usize, order: &[Runs], fulfills: &[bool]) -> Vec<(usize, bool)> {
        if order[i] == Runs::Unknown {
            return vec![];
        }
        let others = (order.iter().enumerate()).filter(|&(j, _)| j != i && !fulfills[j]);
        others
            .filter(|(_, r)| matches!(r, Runs::Either | Runs::Wrapped))
            .map(|(j, r)| (j, *r == Runs::Wrapped))
            .collect()
    }

    /// Input `f` rejected: on to `next`, leaving it as it is, where one of those `behind`, still
    /// pending, rejected before.
    pub(super) fn wait_behind(
        &mut self,
        f: Local,
        (children, done): (&[Child], &[Local]),
        behind: &[(usize, bool)],
        next: BlockId,
    ) {
        for &(j, wraps) in behind {
            let Child::Heap(other) = &children[j] else {
                continue;
            };
            let (ask, on) = (self.new_block(), self.new_block());
            self.branch(Operand::Copy(Place::local(done[j])), on, ask);
            self.switch_to(ask);
            let first = Place::local(self.temp(Ty::U32));
            self.assign(first.clone(), Rvalue::Use(cint(0, Ty::U32)));
            let args = vec![
                Operand::Copy(Place::local(f)),
                Operand::Copy(Place::local(*other)),
                Self::cbool(wraps),
            ];
            self.sched_job(Job::AllBehind, args, Some(first.clone()));
            let ne = Rvalue::Binary(BinOp::Ne, Operand::Copy(first), cint(0, Ty::U32));
            let first = self.rvalue_temp(Ty::Bool, ne);
            self.branch(first, next, on);
            self.switch_to(on);
        }
    }
}
