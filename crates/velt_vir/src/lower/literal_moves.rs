//! Moves out of a local that a later operand of the same literal still reads (#2258).
//!
//! The move analysis (`velt_sema::moves`, `operands`) checks the operands of a literal (object,
//! array, tuple, variant) as JavaScript evaluates them, with each moved place moved only once
//! all of them are evaluated: `{ title: p.name, body: show(p) }` reads `p` whole after
//! `p.name` is taken. Most moves leave the moved bits in the local (`moved_fields`), so the
//! later read sees them. But a move out of a part of a local that stays owned (the payload of
//! a narrowed `p: T | null`, a field of a local with a drop flag) leaves the all-zero value
//! behind at once (`take_part`), and a move out of a narrowed union member drops the rest of
//! the member (`move_member_field`): the later read would see an empty string, or freed memory.
//! Such an operand is read in place and shared instead (a reference of its own) when it is a
//! string: the local keeps its part and drops it as usual. Otherwise it is lowered after the
//! operands that follow it, the order the move analysis checks, unless one of them may write
//! the local (`{ a: b.inner, c: run(() => { b.tag = "x"; ... }) }`): then the part is shared
//! too, whatever its kind (#3402): a reference to an object once its type is counted, and a
//! value (an optional object, a plain object type, a tuple, a function, a union of classes)
//! through its share glue, as JavaScript's literal and local refer to the same part. Only a
//! reference to an object whose type is not counted yet is moved where it is (the next pass
//! counts it).
//!
//! A variable moved whole (its last use) is shared the same way when a later operand may assign
//! it (`share_assigned`, #5271).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, LocalId, UseMode};

use super::boxing::ShareKind;
use super::field_absent::is_field_absent;
use super::place::part_root;
use super::sequence::{any_operand, assigns_local, Later};
use super::{unit, FnLower};
use crate::vir::{Operand, Place, Ty};

/// Does evaluating `e` convert an `any` to another type?
pub(super) fn converts_any(e: &hir::Expr) -> bool {
    use hir::{Callee, ExprKind as K, Intrinsic};
    let any_to = matches!(
        &e.kind,
        K::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            ..
        }
    );
    if any_to || e.fails_conversion() {
        return true;
    }
    let mut found = false;
    super::frame_envs::children(e, &mut |x| found = found || converts_any(x));
    found
}

impl FnLower<'_, '_> {
    /// `consume` each of `es` in order, snapshotting a value that a later one may change
    /// (`[xs[0], grow(xs)]` reads `xs[0]` before `grow` reallocates `xs`, #580). A value stays
    /// the scope's to drop until all of them are evaluated, as an owned argument does
    /// (`pending_owned`): an error a later one throws frees it (`[[i], boom()]`, #3126).
    pub(super) fn consume_each(&mut self, es: &[hir::Expr]) -> Vec<Operand> {
        self.consume_parts(es, false)
    }

    /// [`Self::consume_each`]; `sparse`: a field left absent is a unit operand.
    pub(super) fn consume_parts(&mut self, es: &[hir::Expr], sparse: bool) -> Vec<Operand> {
        // The elements of an array literal going into the caller's container in a `read`
        // callback (caller_stores.rs `Held::Elems`).
        let to_caller = std::mem::take(&mut self.read_info.elems_to_caller);
        let later = self.later_each(es);
        // A move out of a part of a local a later operand reads (#2258, literal_moves.rs).
        let parts = match to_caller {
            true => vec![None; es.len()],
            false => self.part_moves_read_later(es),
        };
        let mut vals = Vec::with_capacity(es.len());
        let mut deferred = vec![];
        let mut pending = vec![];
        for (i, ((e, later), part)) in es.iter().zip(later).zip(parts).enumerate() {
            // Nothing: the object is made of zeros there (`sparse_agg`).
            if sparse && is_field_absent(e) {
                self.note_absent(e);
                vals.push(unit());
                continue;
            }
            let shared = self.share_assigned(e, &es[i + 1..], later);
            let e = shared.as_ref().unwrap_or(e);
            let v = match part {
                _ if to_caller => self.keep_for_caller(e),
                Some(_) if self.shareable_part(e) => self.consume_shared(e),
                Some(l) if !later.may_write(l) => {
                    deferred.push(i);
                    vals.push(unit());
                    continue;
                }
                Some(_) if self.shared_part(e) => self.consume_shared(e),
                _ => {
                    let view = self.converted_early(e, &es[i + 1..]);
                    self.view_widened(view, |lw| lw.consume(e))
                }
            };
            let v = self.hold_owned(v, e.ty, later);
            vals.push(match to_caller {
                true => v,
                false => self.pending_value(v, e.ty, later, &mut pending),
            });
        }
        for i in deferred {
            vals[i] = self.consume(&es[i]);
        }
        // The literal (or the call) takes them now.
        for p in pending {
            self.take_temp(&p);
        }
        vals
    }

    /// The operand `e` with each variable it moves whole shared instead, when evaluating `later`
    /// (its effects `effects`) may assign that variable: the assignment (a closure's `v = …` in
    /// `[v, set()]`) drops the value the variable holds, which the literal has by then (#5271).
    /// None when it moves no such variable. A promise has one owner and is never shared.
    fn share_assigned(
        &mut self,
        e: &hir::Expr,
        later: &[hir::Expr],
        effects: Later,
    ) -> Option<hir::Expr> {
        if !effects.locals {
            return None;
        }
        let mut moved = vec![];
        moved_whole(e, &mut |x, l| moved.push((x.clone(), l)));
        moved.retain(|(x, l)| {
            let ty = self.sub(x.ty);
            effects.may_write(*l)
                && (self.closure_assigns(*l) || later.iter().any(|y| assigns_local(y, *l)))
                && !matches!(
                    self.cx.share_kind(ty),
                    ShareKind::Plain | ShareKind::Promise
                )
        });
        if moved.is_empty() {
            return None;
        }
        let mut e = e.clone();
        share_whole(&mut e, &|l| moved.iter().any(|(_, m)| *m == l));
        Some(e)
    }

    /// The owned operand at `p` (of type `ty`: a call's argument, a literal's element), when an
    /// operand after it (`later`) may throw: registered for dropping until the call or the literal
    /// takes it, so an error a later operand throws frees it (`f(x, g())` where `g` throws), as it
    /// does a temporary. Unregistered (`take_temp`) once every operand is evaluated.
    pub(super) fn pending_owned(
        &mut self,
        p: Place,
        ty: hir::TyId,
        later: Later,
        pending: &mut Vec<Place>,
    ) {
        if !later.may_throw() || self.dead() || !self.tracked(ty) {
            return;
        }
        let ty = self.sub(ty);
        self.own_place(p.clone(), ty);
        pending.push(p);
    }

    /// [`pending_owned`](Self::pending_owned) for an owned scalar argument `v` (a pointer to
    /// its object), first copied to a temporary of its own when it needs to be.
    pub(super) fn pending_scalar(
        &mut self,
        v: Operand,
        ty: hir::TyId,
        later: Later,
        pending: &mut Vec<Place>,
    ) -> Operand {
        if !later.may_throw() || self.dead() || !self.tracked(ty) {
            return v;
        }
        let vt = self.vty(ty);
        let tmp = self.copy_to_temp(v, vt);
        self.pending_owned(Place::local(tmp), ty, later, pending);
        Operand::Copy(Place::local(tmp))
    }

    /// The owned value `v` (of type `ty`) of an operand, registered for dropping until the
    /// operands after it (`later`) are evaluated, in a temporary of its own when one of them
    /// may throw.
    fn pending_value(
        &mut self,
        v: Operand,
        ty: hir::TyId,
        later: Later,
        pending: &mut Vec<Place>,
    ) -> Operand {
        match self.vty(ty) {
            Ty::Agg(_) if !later.may_throw() || self.dead() || !self.tracked(ty) => v,
            vt @ Ty::Agg(_) => {
                let tmp = self.copy_to_temp(v, vt);
                self.pending_owned(Place::local(tmp), ty, later, pending);
                Operand::Copy(Place::local(tmp))
            }
            _ => self.pending_scalar(v, ty, later, pending),
        }
    }

    /// For each of `es`: the local it moves a part out of, when a later one reads that local.
    pub(super) fn part_moves_read_later(&mut self, es: &[hir::Expr]) -> Vec<Option<LocalId>> {
        let roots: Vec<Option<LocalId>> = es.iter().map(|e| self.zeroing_move_root(e)).collect();
        let wanted: FxHashSet<LocalId> = roots.iter().flatten().copied().collect();
        if wanted.is_empty() {
            return vec![None; es.len()];
        }
        // One pass from the end: the wanted locals the operands after each one read.
        let mut out = vec![None; es.len()];
        let mut read = FxHashSet::default();
        for (i, e) in es.iter().enumerate().rev() {
            out[i] = roots[i].filter(|l| read.contains(l));
            reads(e, &wanted, &mut read);
        }
        out
    }

    /// Can the part `e` moves be shared instead? A string: a share is a reference of its own.
    /// A value holding objects is not shared here, as sharing it shares its parts with the
    /// local's (an inline object's fields); it is lowered later instead.
    pub(super) fn shareable_part(&mut self, e: &hir::Expr) -> bool {
        let ty = self.sub(e.ty);
        matches!(self.cx.kind(ty), hir::TyKind::Str)
    }

    /// Can the part `e` moves be shared when a later operand may write its local? A value with
    /// parts of its own (an optional object, a plain object type, a tuple, a union), a function,
    /// an interface value or a `shared<T>` through its share; a reference to an object as a
    /// reference of its own, which the next pass counts (`note_share`) when its type is not
    /// counted yet (until then the part is moved where it is). A plain value is copied as it is
    /// moved.
    pub(super) fn shared_part(&mut self, e: &hir::Expr) -> bool {
        let ty = self.sub(e.ty);
        match self.cx.share_kind(ty) {
            ShareKind::Value | ShareKind::Closure | ShareKind::Dyn | ShareKind::Shared => true,
            ShareKind::Object => {
                self.cx.note_share(ty);
                self.cx.counted(ty)
            }
            // A promise has one owner (sema never shares it); a plain value is copied as it is
            // moved, and a string is `shareable_part`'s.
            ShareKind::Promise | ShareKind::Plain | ShareKind::Str => false,
        }
    }

    /// `e` for a `shareable_part` or a `shared_part`: the moved part read in place, then
    /// shared. The share is owned by the caller, as `consume` hands over a value: the literal
    /// takes it, and `consume_each` registers it for dropping while later operands may throw.
    pub(super) fn consume_shared(&mut self, e: &hir::Expr) -> Operand {
        let mut borrowed = e.clone();
        set_outer_mode(&mut borrowed, UseMode::Borrow);
        let ty = self.sub(e.ty);
        let v = self.expr(&borrowed);
        self.share_value(v, ty)
    }

    /// The local `e` moves a part out of, when the move empties or drops that part in the
    /// local itself (`field_expr`): not a whole local, not a field the local just stops
    /// dropping (`moved_fields`), not a proxied field (read through the proxy).
    pub(super) fn zeroing_move_root(&mut self, e: &hir::Expr) -> Option<LocalId> {
        use hir::ExprKind as K;
        match &e.kind {
            K::Field {
                base,
                index,
                mode: UseMode::Move,
            } => {
                let bty = self.sub(base.ty);
                if self.cx.trapped_field(bty, *index) {
                    return None;
                }
                if let K::Local(id, _) = &base.kind {
                    if !self.info[id.0 as usize].zero_parts {
                        return None;
                    }
                }
                self.droppable_root(base)
            }
            K::UnwrapSome(base, UseMode::Move)
            | K::UnwrapVariant {
                expr: base,
                mode: UseMode::Move,
                ..
            } => match base.kind {
                K::Local(..) => None,
                _ => self.droppable_root(base),
            },
            _ => None,
        }
    }

    /// The local `base` is a part of, when this function owns it.
    fn droppable_root(&self, base: &hir::Expr) -> Option<LocalId> {
        part_root(base).filter(|id| self.info[id.0 as usize].droppable)
    }
}

/// Add to `read` the locals of `wanted` that evaluating `e` may read (all of them for a shape
/// `any_operand` does not look into).
fn reads(e: &hir::Expr, wanted: &FxHashSet<LocalId>, read: &mut FxHashSet<LocalId>) {
    use hir::ExprKind as K;
    match &e.kind {
        K::Lit(_) | K::Global(_) | K::FnRef(..) => {}
        K::Local(l, _) => {
            if wanted.contains(l) {
                read.insert(*l);
            }
        }
        K::AdtLit { fields: xs, .. } | K::Tuple(xs) => {
            for x in xs {
                reads(x, wanted, read);
            }
        }
        _ => {
            let known = any_operand(e, &mut |x| {
                reads(x, wanted, read);
                false
            });
            if known.is_none() {
                read.extend(wanted.iter().copied());
            }
        }
    }
}

/// `f` for each variable `e` gives away whole: `e` itself, or what it converts.
fn moved_whole(e: &hir::Expr, f: &mut dyn FnMut(&hir::Expr, LocalId)) {
    use hir::ExprKind as K;
    match &e.kind {
        K::Local(l, UseMode::Move) => f(e, *l),
        K::Cast(x) | K::Upcast(x) | K::Downcast(x) | K::WrapSome(x) | K::ToDyn { expr: x, .. } => {
            moved_whole(x, f)
        }
        K::Variant { args: xs, .. }
        | K::AdtLit { fields: xs, .. }
        | K::ArrayLit(xs)
        | K::Tuple(xs) => xs.iter().for_each(|x| moved_whole(x, f)),
        _ => {}
    }
}

/// Shares the variables of [`moved_whole`] that `which` holds for, in `e` itself.
fn share_whole(e: &mut hir::Expr, which: &dyn Fn(LocalId) -> bool) {
    use hir::{Callee, ExprKind as K, Intrinsic};
    match &mut e.kind {
        K::Local(l, m @ UseMode::Move) if which(*l) => {
            *m = UseMode::Borrow;
            let read = e.clone();
            e.kind = K::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args: vec![read],
            };
        }
        K::Cast(x) | K::Upcast(x) | K::Downcast(x) | K::WrapSome(x) | K::ToDyn { expr: x, .. } => {
            share_whole(x, which)
        }
        K::Variant { args: xs, .. }
        | K::AdtLit { fields: xs, .. }
        | K::ArrayLit(xs)
        | K::Tuple(xs) => xs.iter_mut().for_each(|x| share_whole(x, which)),
        _ => {}
    }
}

/// Make the outermost projection of `e` a `mode` read.
fn set_outer_mode(e: &mut hir::Expr, mode: UseMode) {
    use hir::ExprKind as K;
    match &mut e.kind {
        K::Field { mode: m, .. } | K::UnwrapSome(_, m) | K::UnwrapVariant { mode: m, .. } => {
            *m = mode
        }
        _ => {}
    }
}
