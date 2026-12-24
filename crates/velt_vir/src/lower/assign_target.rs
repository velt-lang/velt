//! The object an assignment writes to is fixed before its right-hand side runs (JS evaluates
//! the reference first). In `o.inner.v = f()` and `o.inner.v += f()`, when `f` replaces
//! `o.inner`, JavaScript writes to the object `o.inner` held before the call, and the new
//! object keeps its value (#581, #622). Only targets inside a class object or a boxed object
//! literal (an object type another name shares, #876) reached through a place the right-hand
//! side may change are affected, and only there is anything paid (an object literal stored
//! inline that the right-hand side may replace is a compile error, `velt_sema`
//! `replaced_holders`):
//! - a counted object is retained before the right-hand side and written through that
//!   reference afterwards (released at the end of the statement);
//! - an object that is not counted has a single owner, the field or variable it was read from.
//!   The links from the nearest counted object on the path (or from the root variable) down to
//!   it are all single owners too, so that counted object is retained for the statement (it
//!   may survive elsewhere when the right-hand side detaches it from the root), and after the
//!   right-hand side the target object is read again through it. When it still holds the same
//!   object, the write goes there; otherwise one of those links was replaced, which freed the
//!   old object, the write cannot be observed, and it is skipped. (The allocator may hand the
//!   freed address to an object installed at the same place during the call; that object is
//!   then written, as before: #825.)

use std::collections::VecDeque;

use velt_sema::hir::{self, PassMode, TyId, TyKind};

use super::module_state::{walk_block_all, walk_expr_all};
use super::sequence::{root_local, Later};
use super::{ice, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

/// The object an assignment target lies in, read before the right-hand side.
pub(super) struct PinnedObject {
    /// A temporary holding the object pointer.
    object: crate::vir::Local,
    /// Retained for the statement: the write goes through `object`.
    counted: bool,
    /// The address of the HIR expression whose value `object` is ([`FnLower::place_after`]).
    base: usize,
    /// Projections of the target place up to the pointer (the place `object` was read from).
    depth: usize,
    /// For an uncounted object: the nearest counted object on the path, retained for the
    /// statement, with the projections of the target place up to its pointer.
    owner: Option<(crate::vir::Local, usize)>,
}

/// What keeps an assignment's target while the right-hand side runs.
pub(super) enum Pinned {
    Object(PinnedObject),
    /// The target lies in an object literal or a tuple stored inline in a variable that only assignments of
    /// the right-hand side itself replace: this is set where one runs. Nothing else refers to the
    /// old object (another name would make it a counted box), so its write is left out then.
    Replaced(crate::vir::Local),
}

/// Is `e` itself an assignment of the whole of variable `l`?
fn sets(e: &hir::Expr, l: hir::LocalId) -> bool {
    use hir::ExprKind as K;
    match &e.kind {
        K::Assign { place, .. } | K::CompoundAssign { place, .. } => {
            matches!(place.kind, K::Local(x, _) if x == l)
        }
        _ => false,
    }
}

impl FnLower<'_, '_> {
    /// Read the object `place` lies in before the right-hand side `rhs` (whose effects are `later`)
    /// runs, when that may replace it. `pre`: the target's index operands, evaluated already.
    pub(super) fn pin_target(
        &mut self,
        place: &hir::Expr,
        pre: &VecDeque<Operand>,
        (rhs, later): (&[&hir::Expr], Later),
    ) -> Option<Pinned> {
        if !later.any() || self.dead() {
            return None;
        }
        let Some((base, cty)) = self.object_hop(place) else {
            return self.note_replacing(place, rhs);
        };
        // The objects (class or boxed) above the target's: `hops` (the target's own pointer is `bp`).
        let (bp, hops) = self.class_path(base, &mut pre.clone());
        // A variable that is not in a cell changes only by an assignment in the right-hand side
        // itself (`t.next = t = new N()`, `o.v = (o = p).v`) or in a closure it may run.
        if bp.proj.is_empty() && !root_local(base).is_some_and(|l| self.may_set(l, rhs, later)) {
            return None;
        }
        self.test_pinned(place, base, &bp);
        let depth = bp.proj.len();
        let object = self.copy_to_temp(Operand::Copy(bp.clone()), Ty::Ptr);
        let counted = self.cx.counted(cty);
        let mut owner = None;
        if counted {
            let c = self.count_ptr(Operand::Copy(Place::local(object)), cty);
            self.retain_of(c, cty);
            self.own_temp(object, cty);
        } else if let Some(&(at, aty)) = hops.iter().rev().find(|(_, t)| self.cx.counted(*t)) {
            // A pointer held directly in a variable outside a cell survives the right-hand
            // side; reading the path again from the root is enough.
            if at > 0 {
                let anc = Place {
                    local: bp.local,
                    proj: bp.proj[..at].to_vec(),
                };
                let anc = self.copy_to_temp(Operand::Copy(anc), Ty::Ptr);
                let c = self.count_ptr(Operand::Copy(Place::local(anc)), aty);
                self.retain_of(c, aty);
                self.own_temp(anc, aty);
                owner = Some((anc, at));
            }
        }
        Some(Pinned::Object(PinnedObject {
            object,
            counted,
            base: std::ptr::from_ref(base).addr(),
            depth,
            owner,
        }))
    }

    /// [`Pinned::Replaced`] for a target in an object literal or a tuple stored inline in a variable that
    /// `rhs` itself assigns (one a closure assigns is a counted object: `note_replaced_owner`).
    fn note_replacing(&mut self, place: &hir::Expr, rhs: &[&hir::Expr]) -> Option<Pinned> {
        let (l, _) = self.inline_owner(place)?;
        let mut found = false;
        for e in rhs {
            walk_expr_all(e, &mut |x| found |= sets(x, l));
        }
        if !found || self.info[l.0 as usize].in_cell {
            return None;
        }
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        let flag = self.copy_to_temp(no, Ty::Bool);
        self.replacing.push((l, flag));
        Some(Pinned::Replaced(flag))
    }

    /// Variable `l` is given another value: tell the assignments that write into the old one.
    pub(super) fn note_replaced(&mut self, l: hir::LocalId) {
        for (x, flag) in self.replacing.clone() {
            if x == l {
                let yes = Operand::Const(Const::Bool(true), Ty::Bool);
                self.assign(Place::local(flag), Rvalue::Use(yes));
            }
        }
    }

    /// The variable that holds field `place` in an object literal stored inline, with the
    /// literal's type.
    fn inline_owner(&mut self, place: &hir::Expr) -> Option<(hir::LocalId, TyId)> {
        let (e, owner) = self.inline_root(place, true)?;
        match e.kind {
            hir::ExprKind::Local(l, _) => Some((l, owner)),
            _ => None,
        }
    }

    /// What field `place` of an object literal stored inline starts from, with its type.
    /// `tuples`: or of a tuple.
    fn inline_root<'e>(
        &mut self,
        place: &'e hir::Expr,
        tuples: bool,
    ) -> Option<(&'e hir::Expr, TyId)> {
        let mut e = place;
        let mut owner = None;
        while let hir::ExprKind::Field { base, .. } = &e.kind {
            let bty = self.sub(base.ty);
            let inline = match self.cx.kind(bty) {
                TyKind::Adt(..) => true,
                TyKind::Tuple(_) => tuples,
                _ => false,
            };
            if self.holder(bty) || !inline {
                return None;
            }
            owner = Some(bty);
            e = base;
        }
        Some((e, owner?))
    }

    /// May evaluating `rhs` (with the effects `later`) assign variable `l`, which is in no cell, as
    /// a whole: in an assignment of its own, or in a closure ([`closure_may_set`])?
    ///
    /// [`closure_may_set`]: Self::closure_may_set
    fn may_set(&mut self, l: hir::LocalId, rhs: &[&hir::Expr], later: Later) -> bool {
        let mut found = self.closure_may_set(l, rhs, later);
        for e in rhs {
            walk_expr_all(e, &mut |x| found |= sets(x, l));
        }
        found
    }

    /// The same in a closure `rhs` makes, or in one made before that a call in it may run.
    pub(super) fn closure_may_set(
        &mut self,
        l: hir::LocalId,
        rhs: &[&hir::Expr],
        later: Later,
    ) -> bool {
        if (self.closure_written.contains(&l) || self.closure_assigns(l))
            && (later.may_write(l) || later.memory)
            && rhs.iter().any(|e| self.variable_writes(e).all)
        {
            return true;
        }
        let mut found = false;
        for e in rhs {
            walk_expr_all(e, &mut |x| {
                if let hir::ExprKind::Closure(d) = x.kind {
                    found = found || self.closure_sets(d).contains(&l);
                }
            });
        }
        found
    }

    /// The variables of its creator closure `def` assigns as a whole, itself or in a closure it
    /// makes: the ones it borrows and the ones in cells.
    pub(super) fn closure_sets(&self, def: hir::DefId) -> Vec<hir::LocalId> {
        let f = self.cx.fn_def(def);
        let mut set = vec![];
        walk_block_all(&f.body.block, &mut |x| match &x.kind {
            hir::ExprKind::Closure(d) => set.extend(self.closure_sets(*d)),
            hir::ExprKind::Assign { place, .. } | hir::ExprKind::CompoundAssign { place, .. } => {
                if let hir::ExprKind::Local(l, _) = place.kind {
                    set.push(l);
                }
            }
            _ => {}
        });
        f.captures
            .iter()
            .filter(|c| c.mode == PassMode::BorrowMut || f.body.locals[c.inner.0 as usize].boxed)
            .filter(|c| set.contains(&c.inner))
            .map(|c| c.outer)
            .collect()
    }

    /// Before `value` is assigned to field `place` (or its text is appended): an object literal
    /// stored inline in a variable (also a module's) that a call in `value` may replace (`o.v = reset()`) is a
    /// counted object of its own from the next pass on, so that the one to write to can be kept.
    pub(super) fn note_replaced_owner(&mut self, place: &hir::Expr, value: &hir::Expr) {
        let Some((e, owner)) = self.inline_root(place, false) else {
            return;
        };
        let later = self.later_of(value);
        let replaced = later.any()
            && match e.kind {
                hir::ExprKind::Local(l, _) if self.info[l.0 as usize].in_cell => {
                    self.may_set(l, &[value], later)
                }
                hir::ExprKind::Local(l, _) => self.closure_may_set(l, &[value], later),
                hir::ExprKind::Global(d) => {
                    self.slot_reassigned(d) && {
                        let w = self.variable_writes(value);
                        w.all || w.globals.contains(&d)
                    }
                }
                _ => false,
            };
        if replaced {
            self.cx.note_share(owner);
        }
    }

    /// The target `place` after the right-hand side: in the object `pin` retained, else formed
    /// again. An element the right-hand side took out of its array is not there to be read again
    /// (`xs[1][1] = xs.pop()![1]`, #5688).
    pub(super) fn place_after(
        &mut self,
        pin: Option<&Pinned>,
        place: &hir::Expr,
        pre: &mut VecDeque<Operand>,
    ) -> Place {
        self.pinned_base = match pin {
            Some(Pinned::Object(p)) if p.counted => Some((p.base, Place::local(p.object))),
            _ => None,
        };
        let p = self.place_expr_with(place, pre);
        self.pinned_base = None;
        p
    }

    /// Store into the target place `p` ([`Self::place_after`]) with `write`, in the
    /// object `pin` read before it; `skip` disposes of the new value when that object was
    /// replaced.
    pub(super) fn write_pinned(
        &mut self,
        pin: Option<Pinned>,
        p: Place,
        write: impl FnOnce(&mut Self, Place),
        skip: impl FnOnce(&mut Self),
    ) {
        let pin = match pin {
            None => return write(self, p),
            Some(Pinned::Replaced(flag)) => {
                self.replacing.retain(|(_, f)| *f != flag);
                if self.dead() {
                    return write(self, p);
                }
                let gone = Operand::Copy(Place::local(flag));
                return self.write_unless(gone, |this| write(this, p), skip);
            }
            Some(Pinned::Object(pin)) => pin,
        };
        if pin.counted {
            return write(self, p);
        }
        if !matches!(p.proj.get(pin.depth), Some(Proj::Deref(_))) {
            ice("an assignment target formed again without its object pointer");
        }
        let now = match pin.owner {
            Some((anc, at)) => Place {
                local: anc,
                proj: p.proj[at..pin.depth].to_vec(),
            },
            None => Place {
                local: p.local,
                proj: p.proj[..pin.depth].to_vec(),
            },
        };
        let inside = Place {
            local: pin.object,
            proj: p.proj[pin.depth..].to_vec(),
        };
        if self.dead() {
            return write(self, inside);
        }
        let old = Operand::Copy(Place::local(pin.object));
        let now = Operand::Copy(now);
        let gone = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, now, old));
        self.write_unless(gone, |this| write(this, inside), skip);
    }

    /// `write`, or `skip` when `gone`.
    fn write_unless(
        &mut self,
        gone: Operand,
        write: impl FnOnce(&mut Self),
        skip: impl FnOnce(&mut Self),
    ) {
        let (skip_block, store, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(gone, skip_block, store);
        self.switch_to(store);
        write(self);
        self.goto(join);
        self.switch_to(skip_block);
        skip(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// Drop the value `v` (of type `ty`) an assignment skipped.
    pub(super) fn drop_unstored(&mut self, v: &Operand, ty: TyId) {
        if self.cx.needs_drop(ty) {
            let p = self.place_of(v.clone(), ty);
            self.drop_glue(p, ty);
        }
    }

    /// The place of `e` (formed as `place_expr_with` does), with every object pointer (class or box) on
    /// its trailing run of fields: the projections up to that pointer and the class type, from
    /// the root inwards. A view's field read through its trap is a root (`proxy_field_root`).
    fn class_path(
        &mut self,
        e: &hir::Expr,
        pre: &mut VecDeque<Operand>,
    ) -> (Place, Vec<(usize, TyId)>) {
        let hir::ExprKind::Field { base, index, .. } = &e.kind else {
            return (self.place_expr_with(e, pre), Vec::new());
        };
        // An element of a `[X, ...A]` at a union of tuples is reached through a pointer to the
        // member's field (tuple_rest_union.rs): a root, like a view's field.
        // At an array `A` it is an element of an array (tuple_rest_array.rs).
        let part = self.tuple_rest_union(base).is_some() || self.tuple_rest_array(base).is_some();
        if self.proxy_field_root(e) || part {
            return (self.place_expr_with(e, pre), Vec::new());
        }
        let bty = self.sub(base.ty);
        let (bp, mut hops) = self.class_path(base, pre);
        if self.holder(bty) {
            hops.push((bp.proj.len(), bty));
        }
        (self.field_place(&bp, bty, *index), hops)
    }

    /// Is `t` reached through a pointer of its own: a class object, or an object type or array
    /// stored as a counted box (an object literal another name shares, #876)?
    fn holder(&self, t: TyId) -> bool {
        self.cx.is_class(t) || self.cx.boxed(t)
    }

    /// The base of the class object or box the field `place` lies in (through fields of inline
    /// structs), with the class type.
    fn object_hop<'e>(&mut self, place: &'e hir::Expr) -> Option<(&'e hir::Expr, TyId)> {
        let hir::ExprKind::Field { base, .. } = &place.kind else {
            return None;
        };
        let bty = self.sub(base.ty);
        if self.holder(bty) {
            return Some((base, bty));
        }
        match self.cx.kind(bty) {
            TyKind::Adt(..) | TyKind::Tuple(_) => self.object_hop(base),
            _ => None,
        }
    }
}
