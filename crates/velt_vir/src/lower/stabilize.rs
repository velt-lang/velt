//! Stabilized borrows (docs/internals/design/semantics.md "Borrows through counted objects").
//! In unique code the exclusivity rule guarantees that a value borrowed by a call stays put
//! while the call runs. A place reached through a *counted* object has other owners, and the
//! callee may reach the same object through one of them and replace or free what the borrow
//! points to.
//! Such borrows are kept alive for the statement: where the callee, or code it can reach, can assign
//! the place (replaceable.rs), the value is shared into a temporary the callee gets instead of a
//! pointer into the place; a counted value always is, but for an object that what it is read from
//! holds for the call (lent_read.rs `held_for_call`). Anything else is read through containers that
//! are retained ([`FnLower::retained_hop`]).
//! Every borrow examined here is recorded (`Cx::note_projection`), so a container that becomes
//! counted makes the values borrowed through it counted too. A variable held in a shared cell
//! (a closure assigns it) is like a counted container: the value borrowed from it is counted
//! and shared for the statement, so a closure the callee runs cannot free it. A module `let`'s
//! slot is such a cell too: every function reaches it, so the callee may replace its value.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::boxing::ShareKind;
use super::call::Stabilize;
use super::lent_read::Writes;
use super::operand::proj;
use super::sequence::root_local;
use super::FnLower;
use crate::vir::{Const, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// A borrowed argument (or receiver) of a call that may run user code (see the module docs).
    /// `later`: the arguments evaluated after it, before the call.
    pub(super) fn stable_borrow(&mut self, a: &hir::Expr, later: &[hir::Expr]) -> Operand {
        self.stable_borrow_as(a, later, true)
    }

    /// `stable_borrow`, or for a quiet callee (`share` false, quiet.rs) the same facts recorded
    /// (`through_counted`, `in_shared_cell`, identity borrows: what boxing, `noalias` and `hold`
    /// rely on) without the share or retained containers, since nothing the callee runs can
    /// replace or free what the borrow goes through.
    pub(super) fn stable_borrow_as(
        &mut self,
        a: &hir::Expr,
        later: &[hir::Expr],
        share: bool,
    ) -> Operand {
        self.stable_borrow_in(a, later, share, ArgReach::default())
    }

    /// [`stable_borrow_as`](Self::stable_borrow_as) of an argument of a call `reach` says more
    /// about.
    pub(super) fn stable_borrow_in(
        &mut self,
        a: &hir::Expr,
        later: &[hir::Expr],
        share: bool,
        reach: ArgReach,
    ) -> Operand {
        // An instance seen as a class it extends (the receiver of a method it inherits) is the object
        // itself: borrowed as that is.
        if let Some(object) = self.seen_as_base(a) {
            let (from, to) = (self.sub(object.ty), self.sub(a.ty));
            self.cx.note_proxy_cast(from, to);
            return self.stable_borrow_in(object, later, share, reach);
        }
        // A frozen value (frozen.rs): nothing changes it, its box is retained where something
        // could replace its handle (async_fn/sync.rs `shared_value`), and its counts must not
        // change.
        if self.frozen_root(a) {
            return self.frozen_borrow(a);
        }
        let ty = self.sub(a.ty);
        let by_value = self.cx.ty(ty).is_scalar() && self.cx.share_kind(ty) == ShareKind::Plain;
        if by_value {
            return self.borrowed_arg(a);
        }
        let shared = self.through_counted(a, ty)
            || self.in_shared_cell(a)
            || (reach.sibling || reach.moved) && is_part(a);
        // An object that what it is read from holds for the call needs no share, neither here nor
        // against the later arguments (`hold`).
        let writes = match share {
            true => Writes::Of(reach.callee),
            false => Writes::None,
        };
        if self.cx.counted(ty)
            && (is_part(a) || matches!(a.kind, hir::ExprKind::Global(_)))
            && !reach.moved
            && !reach.sibling
            && (shared && share || later.iter().any(|x| self.may_write(x)))
            && self.held_for_call(a, writes, later)
        {
            return self.lent_arg(a, ty);
        }
        if !shared {
            return self.borrowed_arg(a);
        }
        // An `any` holds a counted box (or a plain value its share copies): the callee may
        // replace the place it is read from through a method it runs on it (`show(h.x)` where a
        // method of `h.x` sets `h.x = null`), so it gets a share, as a counted value does.
        if !share && (self.cx.counted(ty) || self.cx.is_dynamic(ty)) {
            return self.borrowed_arg(a);
        }
        if self.cx.counted(ty) || self.cx.is_dynamic(ty) {
            let v = self.expr(a);
            let s = self.share_value(v, ty);
            return self.own_value(s, ty);
        }
        // Retaining the containers keeps them, not what they hold. A value in an array's buffer
        // or a module state slot may be replaced by any callee and dropped, one in a variable's
        // cell by a closure the callee runs, one in a field by a callee that may write the field
        // (replaceable.rs), and one read beside its possible container by a callee that writes
        // through that param, which may replace any object on the way to it, `x` in `g(a, x.s)` too.
        // The callee may read its parameter after that. JavaScript's callee keeps what it was passed.
        // A builder's text is appended to in place: a share would get the appends (#6502).
        let replaceable = !self.builder_text(a)
            && (reach.moved && is_part(a)
                || reach.sibling && is_part(a) && !self.stays_put(a)
                || self.in_array_buffer(a)
                || self.in_module_slot(a)
                || self.may_replace(a, reach));
        if replaceable {
            // Retaining the containers does not keep an element in place: a push through
            // another reference to the array moves its buffer, and `pop`, `truncate` or a store
            // drops the element. The callee gets a share of it instead (a copy for elements
            // that own nothing), as JavaScript passes the value. A share would copy the parts
            // that can be changed in place (tuples, object types stored inline), and any callee
            // may change those (a borrowed param handed to a function value is not read-only),
            // so they are counted instead (`Cx::note_identity_borrow`): in the next pass the
            // element is a counted object, shared above, and the callee changes the element
            // itself, as in JavaScript.
            let parts = self.cx.in_place_parts(ty);
            if !parts.is_empty() {
                for t in parts {
                    self.cx.note_identity_borrow(t);
                }
            } else {
                if !share {
                    return self.borrowed_arg(a);
                }
                if !reach.sibling && !reach.moved && later.iter().all(|x| self.runs_no_code(x)) {
                    if let Some(v) = self.unique_array_elem(a, ty) {
                        return v;
                    }
                }
                let v = self.expr(a);
                let s = self.share_value(v, ty);
                return self.own_value(s, ty);
            }
        }
        let prev = std::mem::replace(&mut self.retain_hops, share);
        let v = self.borrowed_arg(a);
        self.retain_hops = prev;
        v
    }

    /// Is `def` quiet where the one array among `args`, of a view type, is no view (`Quiet::PlainArrays`),
    /// the others being plain values? Not where an argument after the array may replace what it is read
    /// from, before the callee runs, nor where one is lent in place: the trap of a view may free or move
    /// what it lies in, and a push of the callee the buffer.
    pub(super) fn quiet_for_plain_array(&mut self, def: DefId, args: &[hir::Expr]) -> bool {
        if self.cx.boxing.array_views.is_empty() {
            return false;
        }
        let mut array = None;
        for (i, a) in args.iter().enumerate() {
            let ty = self.sub(a.ty);
            if self.cx.array_view(ty) {
                if array.replace(i).is_some() {
                    return false;
                }
            } else if self.through_counted_value(ty) || self.lent_in_place(a, ty) {
                return false;
            }
        }
        let Some(i) = array else { return false };
        if !self.cx.quiet_as(def, super::quiet::Quiet::PlainArrays) {
            return false;
        }
        let later = self.later_each(args)[i];
        let own = super::sequence::root_local(&args[i]);
        !(later.memory || later.locals && later.only.is_none_or(|l| Some(l) == own))
    }

    /// Is `a`, a plain value of type `ty`, given to a callee by the address of the place it is in, which is
    /// no variable of this function that stays as it is?
    fn lent_in_place(&mut self, a: &hir::Expr, ty: TyId) -> bool {
        matches!(self.cx.ty(ty), Ty::Agg(_)) && !self.fixed_local(a)
    }

    /// Does a value of type `ty` hold anything a call could free?
    fn through_counted_value(&mut self, ty: TyId) -> bool {
        self.cx.needs_drop(ty) || self.cx.counted(ty)
    }

    /// The argument `a` of a call that runs no code but the traps of a view it is given
    /// ([`Self::quiet_for_plain_array`]): a view is shared for the call, as the trap may replace the place
    /// it is read from. A plain array, which has elements or no view's header, costs one test.
    pub(super) fn borrow_if_plain(&mut self, a: &hir::Expr) -> Operand {
        let ty = self.sub(a.ty);
        let v = self.stable_borrow_as(a, &[], false);
        if !self.cx.array_view(ty)
            || !(self.through_counted(a, ty) || self.in_shared_cell(a))
            || !self.cx.counted(ty)
            || self.dead()
        {
            return v;
        }
        let arr = Place::local(self.copy_to_temp(v, Ty::Ptr));
        let shared = self.temp(Ty::Bool);
        let flag = |b| Rvalue::Use(Operand::Const(Const::Bool(b), Ty::Bool));
        self.assign(Place::local(shared), flag(false));
        let payload = self.cx.payload_ty(ty);
        let hdr = proj(&arr, Proj::Deref(payload));
        let join = self.new_block();
        self.view_asked(&hdr, join);
        let s = self.share_value(Operand::Copy(arr.clone()), ty);
        self.assign(arr.clone(), Rvalue::Use(s));
        self.assign(Place::local(shared), flag(true));
        self.goto(join);
        self.switch_to(join);
        self.own_flagged(arr.clone(), ty, shared);
        Operand::Copy(arr)
    }

    /// The argument `a`, an object that what it is read from holds for the call
    /// (`held_for_call`): the pointer to it, without a share. The boxing pass is told what a share
    /// would tell it.
    fn lent_arg(&mut self, a: &hir::Expr, ty: TyId) -> Operand {
        self.cx.note_share(ty);
        if let hir::ExprKind::Field { base, .. } = &a.kind {
            let bty = self.sub(base.ty);
            self.cx.note_part_out(bty, ty);
        }
        let v = self.expr(a);
        let t = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        if let Operand::Copy(p) = &t {
            self.locals[p.local.0 as usize].lent = true;
        }
        t
    }

    /// The object `e` is, where `e` only sees an instance as a class it extends.
    fn seen_as_base<'e>(&mut self, e: &'e hir::Expr) -> Option<&'e hir::Expr> {
        let hir::ExprKind::Upcast(object) = &e.kind else {
            return None;
        };
        let mut instance = |t: TyId| {
            let t = self.sub(t);
            match self.cx.kind(t) {
                TyKind::Option(inner, _) => {
                    let inner = self.sub(inner);
                    self.cx.is_class(inner)
                }
                _ => self.cx.is_class(t),
            }
        };
        (instance(object.ty) && instance(e.ty)).then_some(object)
    }

    /// Does the place `e` stay where it is whatever a call does: a path from a variable no closure
    /// can assign, with no field on the way written anywhere? Then nothing can replace or free it
    /// (`k(ctx, o.name)`): what the path starts from lives on, as this frame owns it, its caller keeps
    /// a param's for the call, and a by-reference `const` is shared when its owner goes to a call.
    pub(super) fn stays_put(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(l, _) => {
                let info = &self.info[l.0 as usize];
                !info.indirect && !info.in_cell
            }
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                !self.cx.field_written(bty, *index) && self.stays_put(base)
            }
            K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } | K::Downcast(base) => {
                self.stays_put(base)
            }
            _ => false,
        }
    }

    /// Can the call assign the place `e`, or a part stored inline on the way to it? A counted
    /// object on the way is retained, so what lies outside it no longer matters.
    fn may_replace(&mut self, e: &hir::Expr, reach: ArgReach) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(l, _) => {
                self.info[l.0 as usize].in_cell && self.cx.callee_runs_closures(reach.callee)
            }
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                let written = self.cx.field_written(bty, *index)
                    && self.cx.callee_may_write(reach.callee, bty, *index);
                written || !self.cx.counted(bty) && self.may_replace(base, reach)
            }
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => self.may_replace(base, reach),
            _ => false,
        }
    }

    /// Does the place `e` (of final type `value`) go through a counted object? Records every
    /// container on the way.
    pub(super) fn through_counted(&mut self, e: &hir::Expr, value: TyId) -> bool {
        use hir::ExprKind as K;
        let base = match &e.kind {
            K::Field { base, .. } | K::Index { base, .. } => base,
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => return self.through_counted(base, value),
            _ => return false,
        };
        let bty = self.sub(base.ty);
        self.cx.note_projection(bty, value);
        let inner = self.through_counted(base, value);
        inner || self.cx.counted(bty)
    }

    /// Is the place `e` rooted in a variable held in a shared cell, which a closure the callee
    /// runs may reassign, or in a module state slot, which any function may reassign or change
    /// in place? A variable's value type is then counted (recorded as shared), so the borrow
    /// can share what it reaches from the variable.
    pub(super) fn in_shared_cell(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(l, _) => {
                let info = &self.info[l.0 as usize];
                if !info.in_cell {
                    return false;
                }
                let ty = info.ty;
                self.cx.note_share(ty);
                true
            }
            // A module state slot is a cell every function reaches: the callee may reassign it
            // (when some code does), as a closure may a variable in a cell, or empty an array
            // held there in place (`XS.length = 0`, `splice`), even one nothing reassigns.
            K::Global(d) => {
                let ty = self.sub(e.ty);
                if !self.slot_reassigned(*d)
                    && !(self.slot_of(*d).is_some() && self.contents_replaceable(ty))
                {
                    return false;
                }
                self.cx.note_share(ty);
                true
            }
            // Whatever lies inside a slot, the callee may replace in place (`xs.length = 0`,
            // `reg.items = []`), even when nothing reassigns the slot itself.
            K::Field { base, .. } | K::Index { base, .. } => {
                self.in_shared_cell(base) || self.rooted_in_slot(base)
            }
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => self.in_shared_cell(base),
            _ => false,
        }
    }

    /// Can a call replace or free what a value of `ty` holds in place, even when nothing
    /// reassigns the slot holding it? True for an array (any function may empty or grow it while
    /// a loop, a callback method or a callee walks its buffer), and for a struct, class, object
    /// or tuple with a part that owns something (`REG.items = []`, `REG.child = new T()` frees
    /// the old part while a method borrows it through `this`, or a callee through a parameter).
    /// A module slot holding such a value is counted like a variable in a cell, so those
    /// borrows go through a counted object. Maps need no such rule: their loops re-read the
    /// entries every step and their callbacks get shares (prelude `Map`), so
    /// `const seen = new Map<string, number>()` stays uncounted.
    fn contents_replaceable(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            hir::TyKind::Array(_) => true,
            hir::TyKind::Option(inner, _) => {
                let inner = self.sub(inner);
                self.contents_replaceable(inner)
            }
            hir::TyKind::Tuple(parts) => parts.into_iter().any(|p| self.cx.tracked(p)),
            hir::TyKind::Adt(d, _) if matches!(self.cx.hir.def(d), hir::Def::Adt(_)) => self
                .cx
                .adt_field_tys(ty)
                .into_iter()
                .any(|f| self.cx.tracked(f)),
            _ => false,
        }
    }

    /// Does the place `e` lie in an array's buffer, not behind a counted object inside an
    /// element (which retaining keeps in place)? Called for places `through_counted` or
    /// `in_shared_cell` accepted, so the array is one other references may reach, and for every
    /// argument of a call of a function quiet for borrows, which may push onto an array
    /// (quiet.rs).
    pub(super) fn in_array_buffer(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Index { .. } => true,
            K::Field { base, .. } => {
                let bty = self.sub(base.ty);
                !self.cx.counted(bty) && self.in_array_buffer(base)
            }
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => self.in_array_buffer(base),
            _ => false,
        }
    }

    /// Does the place `e` lie in a module state slot, or inside what one holds? Every function
    /// reaches the slot, so a callee may replace the value there, even behind a counted object
    /// (retaining keeps the object, not what its field holds: `relabel(REG.label)` where
    /// `relabel` sets `REG.label` still sees the old string, as in JavaScript). Called only for
    /// places `in_shared_cell` accepted (the slot itself when a call may change it, or a place
    /// inside a slot).
    fn in_module_slot(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Global(d) => self.slot_of(*d).is_some(),
            K::Field { base, .. } | K::Index { base, .. } => self.in_module_slot(base),
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => self.in_module_slot(base),
            _ => false,
        }
    }

    /// An element `xs[i]` of a boxed array held by a local (or param) that no cell holds: when the
    /// array's count is 1 just before the call, and it is no view of another ([`Self::alone`]),
    /// nothing else reaches it (borrows through counted objects and cells share it for the call), so
    /// the element is borrowed in place; otherwise it is shared into a temporary, dropped after the
    /// call only then. The count is read after every argument is evaluated
    /// ([`Self::finish_borrows`]). Only when no later argument runs code ([`runs_no_code`]): one that
    /// does may create another reference and change the array through it before the call
    /// (`show(xs[0], wrapAndPop(xs))`), which leaves the element dangling whether the count is read
    /// before or after it, so the caller shares the element right away instead. The common case, an
    /// array no alias exists for, costs a load and a branch.
    fn unique_array_elem(&mut self, a: &hir::Expr, ty: TyId) -> Option<Operand> {
        let hir::ExprKind::Index { base, .. } = &a.kind else {
            return None;
        };
        let hir::ExprKind::Local(l, _) = base.kind else {
            return None;
        };
        let aty = self.sub(base.ty);
        let vt = self.cx.ty(ty);
        // A reader of an `RwLock` never sees an array other readers read as unique.
        if !self.cx.boxed(aty)
            || self.cx.lock_counted(aty)
            || self.info[l.0 as usize].in_cell
            || !matches!(vt, Ty::Agg(_))
            || self.cx.share_kind(ty) == ShareKind::Plain
        {
            return None;
        }
        let bp = self.expr(base);
        let bp = Operand::Copy(Place::local(self.copy_to_temp(bp, Ty::Ptr)));
        let v = self.expr(a);
        let elem = self.operand_place(v, vt);
        let tmp = self.temp(vt);
        let shared = self.temp(Ty::Bool);
        let ptr = self.temp(Ty::Ptr);
        self.assign(Place::local(shared), Rvalue::Use(cbool(false)));
        self.own_flagged(Place::local(tmp), ty, shared);
        self.pending_borrows.push(PendingBorrow {
            array: bp,
            array_ty: aty,
            elem,
            tmp,
            shared,
            ptr,
            ty,
        });
        Some(Operand::Copy(proj(&Place::local(ptr), Proj::Deref(vt))))
    }

    /// Is `p` read through the pointer of an element borrow that is still pending?
    pub(super) fn pending_borrow(&self, p: &Place) -> bool {
        self.pending_borrows.iter().any(|b| b.ptr == p.local)
    }

    /// Start lowering the arguments of a call: the pending borrows of an enclosing call's
    /// arguments are set aside.
    pub(super) fn start_borrows(&mut self) -> Vec<PendingBorrow> {
        std::mem::take(&mut self.pending_borrows)
    }

    /// Every argument of the call is evaluated: choose between borrowing each pending element
    /// in place and sharing it (see [`Self::unique_array_elem`]), then restore `outer`.
    pub(super) fn finish_borrows(&mut self, outer: Vec<PendingBorrow>) {
        let mine = std::mem::replace(&mut self.pending_borrows, outer);
        for p in mine {
            let unique = self.alone(p.array, p.array_ty);
            let (in_place, shared, join) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(unique, in_place, shared);
            self.switch_to(in_place);
            self.assign(Place::local(p.ptr), Rvalue::AddrOf(p.elem.clone()));
            self.goto(join);
            self.switch_to(shared);
            self.cx.note_share(p.ty);
            self.share_into(p.elem, Place::local(p.tmp), p.ty);
            let tmp_addr = self.addr(Place::local(p.tmp));
            self.assign(Place::local(p.ptr), Rvalue::Use(tmp_addr));
            self.assign(Place::local(p.shared), Rvalue::Use(cbool(true)));
            self.goto(join);
            self.switch_to(join);
        }
    }

    /// Is the value of `e` (a place) counted itself or a part of a counted value? Moving out of
    /// it would take the value away from its other owners.
    pub(super) fn counted_part(&mut self, e: &hir::Expr) -> bool {
        let ty = self.sub(e.ty);
        let through = self.through_counted(e, ty);
        through || self.cx.counted(ty)
    }

    /// The place holding a pointer to a counted object of type `ty`, about to be dereferenced:
    /// while a stabilized borrow is lowered, the object is retained in a temporary released at
    /// the end of the statement, and the projection continues from that temporary.
    pub(super) fn retained_hop(&mut self, base: &Place, ty: TyId) -> Place {
        if !self.retain_hops || !self.cx.counted(ty) {
            return base.clone();
        }
        let t = self.copy_to_temp(Operand::Copy(base.clone()), Ty::Ptr);
        let c = self.count_ptr(Operand::Copy(Place::local(t)), ty);
        self.retain_of(c, ty);
        self.own_temp(t, ty);
        Place::local(t)
    }
}

/// What is known about the call an argument is passed to.
#[derive(Clone, Copy, Default)]
pub(super) struct ArgReach {
    /// The function called, when it is a direct call (replaceable.rs).
    pub(super) callee: Option<super::replaceable::CalleeId>,
    /// Another argument may hold the container of this one, and the callee may write through
    /// that param: `f(r, r.s)` with `(q, v) => { q.s = "x"; return v; }`.
    pub(super) sibling: bool,
    /// Another argument may hand the callee what this one is a part of, and the callee drops it
    /// when it likes: `take(o, o.name)`. No field needs writing for the part to go.
    pub(super) moved: bool,
}

impl ArgReach {
    /// Of a call through a pointer: `sibling` is all that is known.
    pub(super) fn beside(sibling: bool) -> ArgReach {
        ArgReach {
            sibling,
            ..ArgReach::default()
        }
    }
}

/// Is `e` a part of a place, not the place itself?
fn is_part(e: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    matches!(
        e.kind,
        K::Field { .. }
            | K::Index { .. }
            | K::UnwrapSome(..)
            | K::UnwrapVariant { .. }
            | K::Downcast(_)
    )
}

/// An element borrowed by an argument whose borrow-or-share choice waits for the call
/// ([`FnLower::finish_borrows`]).
pub(super) struct PendingBorrow {
    /// The array's box pointer.
    array: Operand,
    array_ty: TyId,
    /// The element.
    elem: Place,
    /// The share, when one is taken.
    tmp: crate::vir::Local,
    /// Whether `tmp` holds a share (its flagged drop).
    shared: crate::vir::Local,
    /// The pointer the call receives.
    ptr: crate::vir::Local,
    ty: TyId,
}

fn cbool(b: bool) -> Operand {
    Operand::Const(Const::Bool(b), Ty::Bool)
}

/// The place a share reads: `x.c` of `Share(x.c)`.
pub(super) fn shared_place(e: &hir::Expr) -> Option<&hir::Expr> {
    match &e.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } => args.first(),
        _ => None,
    }
}

impl FnLower<'_, '_> {
    /// Does evaluating `e` run no code that could reach an array: a local, a literal, a closure
    /// literal (which only captures), or a plain field, element or numeric cast of one of those?
    /// A copy of an object type's fields (`part_copy_upcast`) makes a new object.
    pub(super) fn runs_no_code(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Lit(_) | K::Local(..) | K::FnRef(..) | K::Closure(_) => true,
            K::Upcast(base) => !self.part_copy_upcast(e) && self.runs_no_code(base),
            K::Field { base, .. } | K::Cast(base) | K::WrapSome(base) => self.runs_no_code(base),
            // An element of an array view may be converted into the view's mirror first,
            // which moves the mirror's buffer (array_view.rs).
            K::Index { base, index, .. } => {
                let bty = self.sub(base.ty);
                !self.cx.array_view(bty) && self.runs_no_code(base) && self.runs_no_code(index)
            }
            _ => false,
        }
    }
}

impl FnLower<'_, '_> {
    /// What argument `i` of a direct call may have changed under it (stabilize.rs): `changed`
    /// says which params the callee modifies though they are `Borrow` (call_def), `modes` how each
    /// argument is passed. A param passed `BorrowMut` counts when the callee writes a field on the
    /// way to argument `i`: `appendJsonString(out, x.name)` writes `out.buf`, which isn't.
    pub(super) fn arg_reach(
        &mut self,
        how: Stabilize,
        args: &[hir::Expr],
        modes: &[PassMode],
        i: usize,
        changed: u64,
    ) -> ArgReach {
        let reach = match how {
            Stabilize::Direct(d) => self.cx.value_param_bits(d, args.len()),
            _ => 0,
        };
        let others = changed | reach;
        let others = if i < 64 { others & !(1 << i) } else { others };
        let callee = match how {
            Stabilize::Direct(d) => Some(d),
            _ => None,
        };
        if !is_part(&args[i]) {
            return ArgReach {
                callee,
                ..ArgReach::default()
            };
        }
        let moved = self.moved_beside(args, modes, i);
        let sibling = match others != 0 {
            true => self.sibling_container(args, i),
            false => {
                self.beside(args, modes, i, PassMode::BorrowMut)
                    && self.callee_writes_path(&args[i], callee)
            }
        };
        ArgReach {
            callee,
            sibling,
            moved,
        }
    }

    /// Is an argument other than `args[i]` passed `Owned` one that may hand the callee what
    /// `args[i]` is a part of, so that the callee may drop it? For a part read from a local, only
    /// an argument that may move that local: `take(o, o.name)`, or `o` handed on inside another
    /// argument. Any other argument is a value of its own, and dropping it leaves what the local
    /// holds (a share, or a by-reference `const`, which is shared when its owner goes to a call):
    /// `this.entries.set(key, value)` lends `this.entries` beside a moved `value` of type `any`.
    fn moved_beside(&mut self, args: &[hir::Expr], modes: &[PassMode], i: usize) -> bool {
        let Some(l) = root_local(&args[i]) else {
            return self.beside(args, modes, i, PassMode::Owned);
        };
        let moves: Vec<bool> = (0..args.len())
            .map(|j| j != i && modes[j] == PassMode::Owned && self.may_move_local(&args[j], l))
            .collect();
        moves.contains(&true) && self.holder_beside(args, i, |j| moves[j])
    }

    /// Is an argument other than `args[i]` passed as `mode`, and may it hold what `args[i]` is a
    /// part of?
    fn beside(&mut self, args: &[hir::Expr], modes: &[PassMode], i: usize, mode: PassMode) -> bool {
        modes.iter().enumerate().any(|(j, m)| *m == mode && j != i)
            && self.holder_beside(args, i, |j| modes[j] == mode)
    }

    /// Can a call of `callee` write a field on the way to the place `e`? An element counts always:
    /// what changes an array in place (`const ys = q.xs; ys.length = 0`) names no field.
    fn callee_writes_path(
        &mut self,
        e: &hir::Expr,
        callee: Option<super::replaceable::CalleeId>,
    ) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                self.cx.callee_may_write(callee, bty, *index)
                    || self.callee_writes_path(base, callee)
            }
            K::Index { .. } => true,
            K::UnwrapSome(base, _)
            | K::UnwrapVariant { expr: base, .. }
            | K::Downcast(base)
            | K::Upcast(base) => self.callee_writes_path(base, callee),
            _ => false,
        }
    }

    /// The reach of the receiver `args[0]` of a method chosen at run time (a virtual or interface
    /// call): which method runs is not known, so one may write through another argument that may
    /// hold the receiver's container. `a.y.len(a)`, where an override of `len` replaces `a.y`
    /// through `a` while `this` still points at the old `a.y`.
    pub(super) fn dispatched_recv_reach(&mut self, args: &[hir::Expr]) -> ArgReach {
        let sibling = is_part(&args[0]) && self.sibling_container(args, 0);
        ArgReach::beside(sibling)
    }

    /// Does an argument beside `args[i]` hold something a part of `args[i]` could lie in: `r` in
    /// `f(r, r.s)`, `xs` in `f(xs, xs[0])`, `rs` in `g(rs, rs0.s)` with `rs0` an element of it, or a
    /// param that may be the same object as the one `w.s` is read from? A callee that changes its
    /// params' insides then replaces what this argument points at. Told apart by type
    /// ([`can_hold`](Self::can_hold)).
    pub(super) fn sibling_container(&mut self, args: &[hir::Expr], i: usize) -> bool {
        self.holder_beside(args, i, |_| true)
    }

    /// [`sibling_container`](Self::sibling_container), of the arguments `which` picks.
    fn holder_beside(
        &mut self,
        args: &[hir::Expr],
        i: usize,
        which: impl Fn(usize) -> bool,
    ) -> bool {
        use hir::ExprKind as K;
        let mut bases = vec![];
        let mut e = &args[i];
        while let K::Field { base, .. }
        | K::Index { base, .. }
        | K::UnwrapSome(base, _)
        | K::UnwrapVariant { expr: base, .. }
        | K::Downcast(base)
        | K::Upcast(base) = &e.kind
        {
            bases.push(self.sub(base.ty));
            e = base;
        }
        if bases.is_empty() {
            return false;
        }
        (args.iter().enumerate()).any(|(j, o)| {
            let ty = self.sub(o.ty);
            j != i && which(j) && self.can_hold(ty, &bases, &mut Vec::new())
        })
    }

    /// Can a value of type `t` be one of `bases`, or hold one at any depth? An object can be any
    /// object, an interface, `any` or type parameter anything, and an array or tuple one of its own
    /// type or one its elements can.
    fn can_hold(&mut self, t: TyId, bases: &[TyId], seen: &mut Vec<TyId>) -> bool {
        if bases.contains(&t) {
            return true;
        }
        if seen.contains(&t) {
            return false;
        }
        seen.push(t);
        match self.cx.kind(t) {
            TyKind::Dyn(..) | TyKind::Param(_) => true,
            TyKind::Option(x, _) | TyKind::Array(x) | TyKind::Shared(x) => {
                let x = self.sub(x);
                self.can_hold(x, bases, seen)
            }
            TyKind::Map(a, b) => {
                let (a, b) = (self.sub(a), self.sub(b));
                self.can_hold(a, bases, seen) || self.can_hold(b, bases, seen)
            }
            TyKind::Tuple(xs) => xs.into_iter().any(|x| {
                let x = self.sub(x);
                self.can_hold(x, bases, seen)
            }),
            TyKind::Adt(..) => {
                (bases.iter()).any(|&b| matches!(self.cx.kind(b), TyKind::Adt(..)))
                    || self
                        .cx
                        .part_types(t)
                        .into_iter()
                        .any(|f| self.can_hold(f, bases, seen))
            }
            _ => false,
        }
    }

    /// Can the place `a` starts from get another value while a call through a function value runs,
    /// so an argument passed by pointer must not still point at it? A variable a closure assigns
    /// by reference (in a cell it is shared, stabilize.rs), or anything this function only reaches
    /// by reference.
    pub(super) fn changes_during_call(&mut self, a: &hir::Expr) -> bool {
        match root_local(a) {
            Some(l) => self.info[l.0 as usize].indirect || self.body_changes(l),
            None => true,
        }
    }
}
