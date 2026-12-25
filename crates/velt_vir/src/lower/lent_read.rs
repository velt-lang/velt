//! Reads that hold no count (#5633): `const p = s.p` of a counted object shares it, as another
//! owner of `s` may replace the field while `p` lives. Where nothing gives a field on the way
//! another value meanwhile, the object `p` refers to is held by `s` for as long as `s` lives, so `p` is a
//! plain pointer when
//!
//! - `s` holds one value from its declaration to the end of its scope, which `p`'s lies in: it is
//!   never assigned, moved or captured (`flags::Scan::fate`), whole or, unless it is counted
//!   itself (what leaves it is a share), in part; and it is a param,
//!   a variable of its own, or a binding by reference known to live as long (`LInfo::held`). What
//!   holds any other binding (a loop's element) may go first.
//! - `p` is only read: whatever keeps it (a `return`, a closure, a store) moves or captures it.
//!   A read of it that keeps the object (`kept.push(p)`, used again) shares it there.
//! - no code of the program assigns the field (`field_assigned`), or the rest of the block that
//!   declares `p`, with what it calls, does not (scope_stores.rs).
//!   A constructor may give its own fields several values, which counts as assigning none, so a
//!   field of a class instance needs the second answer in a constructor, and in a function that
//!   suspends: one started with an unfinished `this` goes on after the constructor did.
//!
//! The object's count then leaves `p` out, so `p` must be nothing whose count is asked for. An
//! array's is: 1 means that no other name of it exists, and an element is then lent to a call
//! without a count (`unique_array_elem`), here or in a function `p` is passed to. So an array is
//! always counted. An object's is asked for by `isUnique` and the cleanup of a `using`, of a
//! variable, which then counts (`flags.rs`), or of a value the asking code owns, which has a
//! count of its own.
//!
//! What the read tells the boxing pass stays the same: the object still has two names, so its
//! type is counted when they are compared, and a part taken out of `p` is a share.

use velt_sema::hir::{self, LocalId, TyId, TyKind, UseMode};

use super::flags::{GOES, PARTED};
use super::place::part_root;
use super::stabilize::shared_place;
use super::FnLower;
use crate::vir::{Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The place `let local = init` reads without a count (module docs).
    pub(super) fn lent_read<'e>(
        &mut self,
        local: LocalId,
        init: &'e hir::Expr,
    ) -> Option<&'e hir::Expr> {
        // The common cases first: most variables are given no field, or change.
        if self.info[local.0 as usize].fate & GOES != 0 {
            return None;
        }
        let place = match &init.kind {
            // The last use of the field: out of a counted object, a share as well (place.rs).
            hir::ExprKind::Field {
                base,
                mode: UseMode::Move,
                ..
            } if self.counted_part(base) => init,
            hir::ExprKind::UnwrapSome(base, UseMode::Move)
                if matches!(&base.kind, hir::ExprKind::Field { base, .. }
                    if self.counted_part(base)) =>
            {
                init
            }
            _ => shared_place(init)?,
        };
        let from = self.sub(place.ty);
        let own = &self.info[local.0 as usize];
        let plain = !own.cell && own.weak.is_none() && own.cursor.is_none();
        let same = own.ty == from;
        (plain && same && self.steady(local) && self.held_place(local, place)).then_some(place)
    }

    /// `let local = place`, uncounted: a pointer to the object, never dropped.
    pub(super) fn lend(&mut self, local: LocalId, place: &hir::Expr) {
        let ty = self.info[local.0 as usize].ty;
        self.cx.note_share(ty);
        self.through_counted(place, ty);
        let field = match &place.kind {
            hir::ExprKind::UnwrapSome(base, _) => base,
            _ => place,
        };
        if let hir::ExprKind::Field { base, .. } = &field.kind {
            let bty = self.sub(base.ty);
            self.cx.note_part_out(bty, ty);
        }
        let mut read = place.clone();
        if let hir::ExprKind::Field { mode, .. } | hir::ExprKind::UnwrapSome(_, mode) =
            &mut read.kind
        {
            *mode = UseMode::Borrow;
        }
        let v = self.expr(&read);
        self.info[local.0 as usize].droppable = false;
        if self.dead() {
            return;
        }
        if let Some(l) = self.info[local.0 as usize].vir {
            self.assign(Place::local(l), Rvalue::Use(v));
        }
        self.mark_init(local);
        self.mark_lent(local);
    }

    /// Tells the optimizer that `local` holds no count (vir.rs invariant 15).
    pub(super) fn mark_lent(&mut self, local: LocalId) {
        if let Some(l) = self.info[local.0 as usize].vir {
            self.locals[l.0 as usize].lent = true;
        }
    }

    /// Does the by-reference `const` `pat` of `place` need no count (module docs)?
    pub(super) fn held_binding(&mut self, pat: &hir::Pat, place: &hir::Expr) -> bool {
        let hir::PatKind::Binding(l, _) = pat.kind else {
            return false;
        };
        self.steady(l) && self.held_place(l, place)
    }

    /// Does what `place` starts from hold the object it refers to as long as `local`, declared
    /// as it, lives (module docs)?
    fn held_place(&mut self, local: LocalId, place: &hir::Expr) -> bool {
        let Some(root) = part_root(place) else {
            return false;
        };
        let ty = self.sub(place.ty);
        let object = self.lendable(ty) && !matches!(place.kind, hir::ExprKind::Local(..));
        object
            && self.holds_to_the_end(root)
            && !self.frozen_root(place)
            && self.never_reassigned(local, place)
    }

    /// Is `ty` an object, or an object or null, held as one pointer? Not an array (module docs),
    /// nor what an `RwLock` guards, which keeps the counts of read mode (rc.rs).
    fn lendable(&mut self, ty: TyId) -> bool {
        let object = match self.cx.kind(ty) {
            TyKind::Option(inner, _) => inner,
            _ => ty,
        };
        let kind = matches!(self.cx.kind(object), TyKind::Adt(..));
        kind && self.cx.ty(ty) == Ty::Ptr && !self.cx.lock_counted(object)
    }

    /// Does what variable `root` refers to live to the end of the scope of a name declared after
    /// it: a param, a variable of its own never assigned, moved or captured, or a binding by
    /// reference known to live as long? A param passed by address points to a value the caller keeps
    /// for the call.
    pub(super) fn holds_to_the_end(&mut self, root: LocalId) -> bool {
        let lent = self.asyncx.is_none() && self.own_param(root);
        let steady = self.steady(root);
        let holder = &self.info[root.0 as usize];
        steady
            && (lent || !holder.indirect)
            && !holder.in_cell
            && holder.weak.is_none()
            && holder.gen.is_none()
            && (holder.held || !self.ref_bindings.contains(&root))
    }

    /// Does `l` keep the object it is given to the end of its scope (`LInfo::fate`)? A part
    /// moved out of a counted one is a share, and leaves it whole.
    fn steady(&mut self, l: LocalId) -> bool {
        let info = &self.info[l.0 as usize];
        let (fate, ty) = (info.fate, info.ty);
        if fate & GOES != 0 {
            return false;
        }
        let object = match self.cx.kind(ty) {
            TyKind::Option(inner, _) => inner,
            _ => ty,
        };
        fate & PARTED == 0 || self.cx.counted(object)
    }

    /// Is `l` a param of the function being lowered (not a capture)?
    fn own_param(&self, l: LocalId) -> bool {
        match self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
            Some(hir::Def::Fn(f)) => (f.params[f.captures.len()..].iter()).any(|p| p.local == l),
            _ => false,
        }
    }

    /// Does no code give a field on the way of `place` another value while `local` lives?
    fn never_reassigned(&mut self, local: LocalId, place: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &place.kind {
            K::Local(..) => true,
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                let unfinished = self.ctor_self.is_some() || self.asyncx.is_some();
                let assigned =
                    unfinished && self.is_class(bty) || self.cx.field_assigned(bty, *index);
                (!assigned || !self.scope_may_write(local, bty, *index))
                    && self.never_reassigned(local, base)
            }
            K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } | K::Downcast(base) => {
                self.never_reassigned(local, base)
            }
            _ => false,
        }
    }

    fn is_class(&self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Adt(d, _)
            if matches!(self.cx.hir.def(d), hir::Def::Adt(a) if a.kind == hir::AdtKind::Class))
    }
}
