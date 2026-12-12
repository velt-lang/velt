//! Moves out of a local that a later argument of the same call still reads (#4779), as
//! `literal_moves.rs` does for a literal's operands (#2258).
//!
//! The move analysis checks a call's arguments as JavaScript evaluates them, each moved place
//! moved once all of them are evaluated: `reply(r.socket, "plain " + r.from)` reads `r.from`
//! after `r.socket` is taken. A move out of a narrowed union member drops the rest of the member
//! at once (`move_member_field`), and one out of a part of a local that stays owned leaves the
//! all-zero value behind (`take_part`): the later argument would read an empty string, or freed
//! memory. Such an argument is shared instead when it can be (a string; any shareable part
//! when a later argument may write the local), and otherwise lowered after the others, unless
//! a later one moves a part of the same local too (its move would drop the deferred part).

use velt_sema::hir::{self, LocalId, UseMode};

use super::frame_envs::children;
use super::place::part_root;
use super::sequence::Later;
use super::FnLower;
use crate::vir::{Operand, Place, Ty};

/// How an owned argument that moves a part of a local a later argument reads is lowered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PartArg {
    /// Read in place and shared (`consume_shared`).
    Shared,
    /// Lowered after the other arguments.
    Deferred,
    /// Moved where it is, as before.
    Here,
}

/// What `lower_args` does with an owned argument ([`FnLower::part_operand`]).
pub(super) enum PartOp {
    /// Lowered as any argument.
    Here,
    /// Its part shared: the operand.
    Shared(Operand),
    /// Lowered after the other arguments ([`FnLower::deferred_arg`]).
    Deferred,
}

impl FnLower<'_, '_> {
    /// For `lower_args`: argument `args[i]`, owned, which moves a part of local `part` that a
    /// later argument reads (none: it moves none such).
    pub(super) fn part_operand(
        &mut self,
        args: &[hir::Expr],
        i: usize,
        part: Option<LocalId>,
        later: Later,
        recv: bool,
        pending: &mut Vec<Place>,
    ) -> PartOp {
        let Some(l) = part else {
            return PartOp::Here;
        };
        match self.part_arg(args, i, l, later, recv) {
            PartArg::Here => PartOp::Here,
            PartArg::Deferred => PartOp::Deferred,
            PartArg::Shared => {
                let v = self.consume_shared(&args[i]);
                PartOp::Shared(self.owned_part_operand(v, args[i].ty, later, pending))
            }
        }
    }

    /// For owned argument `args[i]`, which moves a part of local `l` that a later argument
    /// reads (`literal_moves.rs` `part_moves_read_later`): how to lower it. `recv`: a proxied
    /// receiver waits for the first argument's operand, which can't be deferred.
    pub(super) fn part_arg(
        &mut self,
        args: &[hir::Expr],
        i: usize,
        l: LocalId,
        later: Later,
        recv: bool,
    ) -> PartArg {
        let a = &args[i];
        if self.shareable_part(a) || later.may_write(l) && self.shared_part(a) {
            return PartArg::Shared;
        }
        let moved_later = args[i + 1..].iter().any(|e| moves_part(e, l));
        match later.may_write(l) || moved_later || i == 0 && recv {
            true => PartArg::Here,
            false => PartArg::Deferred,
        }
    }

    /// Deferred owned argument `a`, lowered after the others: its operand.
    pub(super) fn deferred_arg(&mut self, a: &hir::Expr) -> Operand {
        match self.vty(a.ty) {
            t @ Ty::Agg(_) => {
                let v = self.owned_arg(a);
                let tmp = self.copy_to_temp(v, t);
                self.addr(Place::local(tmp))
            }
            _ => {
                let view = self.converted_early(a, &[]);
                self.view_widened(view, |lw| lw.owned_arg(a))
            }
        }
    }

    /// The owned value `v` (a share) of an argument of type `ty`, as `lower_args` passes an
    /// owned one: an aggregate in a temporary by its address, registered for dropping until the
    /// call takes it while a later argument may throw.
    fn owned_part_operand(
        &mut self,
        v: Operand,
        ty: hir::TyId,
        later: Later,
        pending: &mut Vec<Place>,
    ) -> Operand {
        match self.vty(ty) {
            t @ Ty::Agg(_) => {
                let tmp = self.copy_to_temp(v, t);
                self.pending_owned(Place::local(tmp), ty, later, pending);
                self.addr(Place::local(tmp))
            }
            _ => {
                let v = self.hold_owned(v, ty, later);
                self.pending_scalar(v, ty, later, pending)
            }
        }
    }
}

/// May evaluating `e` move local `l` or a part of it? A block or a closure is taken to.
fn moves_part(e: &hir::Expr, l: LocalId) -> bool {
    use hir::ExprKind as K;
    match &e.kind {
        K::Local(id, UseMode::Move) if *id == l => return true,
        K::Field {
            base,
            mode: UseMode::Move,
            ..
        }
        | K::UnwrapSome(base, UseMode::Move)
        | K::UnwrapVariant {
            expr: base,
            mode: UseMode::Move,
            ..
        } if part_root(base) == Some(l) => return true,
        K::Block(_) | K::Closure(_) => return true,
        _ => {}
    }
    let mut any = false;
    children(e, &mut |x| any = any || moves_part(x, l));
    any
}
