//! The variables of a `for (let …)` head that live in a cell (cells.rs). JavaScript gives each
//! iteration variables of its own: before the update runs, their values are copied into new
//! ones, so a closure keeps those of the iteration that made it (#914). Here that is a new cell,
//! made only when something else still holds the old one.

use velt_sema::hir::{self, LocalId};

use super::FnLower;
use crate::vir::{Operand, Place, Ty};

/// A `for (let …)` loop around the code being lowered.
pub(super) struct ForHead {
    /// The span of the loop, which its `while` has too.
    span: velt_common::Span,
    lets: Vec<LocalId>,
    /// A closure made in the head may keep the variables the loop starts with: one starts with
    /// more than a literal.
    closures: bool,
}

/// The head of block `b` when it is a `for (let …)` loop: its `let`s and a `while` that spans
/// all of it (sema's `body::loops`).
pub(super) fn for_head(b: &hir::Block) -> Option<ForHead> {
    let (last, head) = b.stmts.split_last()?;
    if !matches!(last.kind, hir::StmtKind::While { .. }) || last.span != b.span {
        return None;
    }
    let (mut lets, mut closures) = (vec![], false);
    for s in head {
        if let hir::StmtKind::Let { local, init } = &s.kind {
            lets.push(*local);
            closures |= init
                .as_ref()
                .is_some_and(|e| !matches!(e.kind, hir::ExprKind::Lit(_)));
        }
    }
    Some(ForHead {
        span: b.span,
        lets,
        closures,
    })
}

impl FnLower<'_, '_> {
    /// The variables in cells the head of the loop at `span` declares, and whether the first
    /// iteration needs new ones too.
    pub(super) fn head_cells(&self, span: velt_common::Span) -> (Vec<LocalId>, bool) {
        let Some(h) = self.for_heads.last().filter(|h| h.span == span) else {
            return (vec![], false);
        };
        let cell = |l: &&LocalId| {
            let i = &self.info[l.0 as usize];
            i.cell && i.vir.is_some() && i.weak.is_none()
        };
        let cells: Vec<LocalId> = h.lets.iter().filter(cell).copied().collect();
        let first = h.closures && !cells.is_empty();
        (cells, first)
    }

    /// The next iteration's own `cells`: each one a closure still holds is left to it, and the
    /// variable gets a new one with the value.
    pub(super) fn renew_cells(&mut self, cells: &[LocalId]) {
        for &id in cells {
            if self.dead() {
                return;
            }
            let info = &self.info[id.0 as usize];
            let (Some(l), ty) = (info.vir, info.ty) else {
                continue;
            };
            let (renew, join) = (self.new_block(), self.new_block());
            let one = self.count_is_one(Operand::Copy(Place::local(l)));
            self.branch(one, join, renew);
            self.switch_to(renew);
            let old = self.copy_to_temp(Operand::Copy(Place::local(l)), Ty::Ptr);
            let v = Operand::Copy(self.local_place(id));
            let v = self.share_value(v, ty);
            let vt = self.cx.ty(ty);
            let v = Operand::Copy(Place::local(self.copy_to_temp(v, vt)));
            self.new_cell(id);
            let p = self.local_place(id);
            self.store(p, v);
            self.release_cell_ptr(Operand::Copy(Place::local(old)), ty);
            self.goto(join);
            self.switch_to(join);
        }
    }
}
