//! A checked read of a variable, where its value is: `match (v) { null => panic, x => x }`, which
//! sema makes of a read that a test before it makes safe for TypeScript, but not for the program
//! (velt_sema `checked_copies`). As any other `match`, its result would be a value of its own,
//! which copies a string at each read (`v.charCodeAt(i)` in a loop over it).
//!
//! The variable must hold one value from its declaration to the end of its scope
//! (`flags::Scan::fate`): what is read then stays where it is, however long the read is used, and
//! whether it is `null` is tested once, where it is declared, when a loop reads it.
//!
//! The variable keeps the value: a `match` over such a read (`v?.m()`) binds it without owning it,
//! though sema, which sees a value of its own there, binds it by move (`FnLower::checked_lent`).

use velt_sema::hir::{self, LocalId, PatKind, UseMode};

use super::flags::{checked_read, CHECKED, GOES};
use super::{FnLower, ScopeKind};
use crate::vir::{Operand, Place, Terminator};

/// Does pattern `p` bind `l` by reference, and nothing else?
fn binds_only(p: &hir::Pat, l: LocalId) -> bool {
    match &p.kind {
        PatKind::Binding(b, UseMode::Borrow) => *b == l,
        PatKind::Some(p) => binds_only(p, l),
        PatKind::Variant { args, .. } => matches!(args.as_slice(), [p] if binds_only(p, l)),
        _ => false,
    }
}

impl FnLower<'_, '_> {
    /// Does `id` hold one value to the end of its scope, in a place of its own?
    fn stays(&self, id: LocalId) -> bool {
        let info = &self.info[id.0 as usize];
        info.fate & GOES == 0 && !info.in_cell && !info.cell && info.weak.is_none()
    }

    /// Tests whether `id`, just declared, holds a value, for the checked reads of it. Not in an
    /// async function, whose variables may live in its future.
    pub(super) fn test_once(&mut self, id: LocalId) {
        let info = &self.info[id.0 as usize];
        if info.fate & CHECKED == 0 || info.vir.is_none() || !self.stays(id) {
            return;
        }
        let ty = info.ty;
        // A type that shared code is lowered for (`shape`) has no kind of its own.
        let option =
            !self.cx.mentions_ph(ty) && matches!(self.cx.kind(ty), hir::TyKind::Option(..));
        if !option || self.dead() || self.asyncx.is_some() || !self.tracked(ty) {
            return;
        }
        let place = self.local_place(id);
        let some = self.option_is_some(&place, ty);
        if let Operand::Copy(p) = some {
            self.info[id.0 as usize].some = Some(p.local);
        }
    }

    /// The value of a checked read (module docs), or `None` when `match (scrutinee) { arms }` is
    /// none, or its value needs no copy.
    pub(super) fn checked_place(
        &mut self,
        scrutinee: &hir::Expr,
        arms: &[hir::Arm],
    ) -> Option<Operand> {
        use hir::ExprKind as K;
        let id = checked_read(scrutinee, arms)?;
        let [value, fail] = arms else {
            return None;
        };
        let K::Local(bound, UseMode::Borrow) = value.body.kind else {
            return None;
        };
        let checked = matches!(fail.pat.kind, PatKind::None | PatKind::Wildcard)
            && value.guard.is_none()
            && fail.guard.is_none()
            && binds_only(&value.pat, bound);
        if !self.stays(id)
            || !checked
            || !self.tracked(value.body.ty)
            || self.frozen_root(scrutinee)
        {
            return None;
        }
        let ty = self.sub(scrutinee.ty);
        let v = self.expr(scrutinee);
        let place = self.place_of(v, ty);
        let other = self.new_block();
        match self.info[id.0 as usize].some {
            Some(some) => {
                let there = self.new_block();
                self.branch(Operand::Copy(Place::local(some)), there, other);
                self.switch_to(there);
            }
            None => self.test_pat(&value.pat, &place, ty, other),
        }
        self.bind_pat(&value.pat, &place, ty, false);
        let v = self.expr(&value.body);
        let read = self.new_block();
        self.goto(read);
        self.switch_to(other);
        self.push_scope(ScopeKind::Temps);
        self.expr(&fail.body);
        self.pop_scope();
        self.terminate(Terminator::Unreachable);
        self.switch_to(read);
        self.checked_lent = true;
        Some(v)
    }
}
