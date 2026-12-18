//! A class whose `[Symbol.dispose]()` hook takes `this` by value (`Cx::keeps_this`) may keep the
//! object it disposes of (`pool.push(this)`, `kept = this`, or only on some paths). Such a class
//! is counted and has a vtable (boxing/mod.rs `Boxing::initial`, layout.rs `hierarchy_headers`),
//! and its hook runs once per object, while the object still has a reference, as in JavaScript:
//! - its drop (`Glue::ObjDrop`, the last reference gone) gives the hook a reference of its own
//!   (the count goes from 0 to 2, one for the drop; to 1 for a hook that borrows `this`), then
//!   goes on as the drop without the hook;
//! - that drop (`Glue::ObjDropDisposed`, also where a `using` cleanup that called the hook goes,
//!   drop.rs `drop_disposed`) frees the object when it holds the last reference; when the hook
//!   kept the object, it lets its reference go and gives the object its class's
//!   `VtableKey::Disposed` table, whose drop is the one without the hook: the object lives on,
//!   and its last drop later frees it without running the hook again.
//!
//!
//! The classes the program disposes of explicitly (`Program::disposed_explicitly`, #4920) are
//! handled the same way: `x[Symbol.dispose]()` calls the hook, then `dropDisposed` of a
//! reference to the object, which leaves an object still held with the `Disposed` table.
//!
//! Without this the drop glue ran the hook after the count reached 0 and freed the object anyway
//! (a pool held a dangling pointer), or ran it again at each later last drop (forever, when it
//! stored `this` again), or recursed when the hook dropped its own `this` (#4085 item 3).

use velt_sema::hir::{DefId, TyId, TyKind};

use super::vtable::VtableKey;
use crate::lower::operand::proj;
use crate::lower::{cint, unit, DropEntry, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Is `ty` a class whose hook may keep `this` (module docs)?
    pub(in crate::lower) fn disposes_kept(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        self.cx.is_class(ty) && self.cx.keeps_this(d) && self.kept_counted(d, ty)
    }

    /// Is the class object counted so its count can be raised and compared: the plain way, or
    /// a weak-capable or lock-set one's (whose release tells a kept object from the last
    /// reference, `released`)?
    fn kept_counted(&mut self, d: DefId, ty: TyId) -> bool {
        self.cx.counted(ty) && self.cx.has_header(d) && !self.cx.freezable(ty)
    }

    /// Is the count word of `ty` one that only its release reads: weakly held (`RC_WEAK`,
    /// std/lang/hooks/weak.velt) or a lock-set object's (`LOCAL`, `STORED`, rc.rs)?
    fn released(&mut self, ty: TyId) -> bool {
        self.cx.weak_capable(ty) || self.cx.lock_counted(ty)
    }

    /// `kept_or_free` of a class whose count only its release reads (`released`): the release
    /// decides. The object gets the `Disposed` table first (the freed one never reads it
    /// again); the last reference goes to `free`, which a release leaves at count 1 (with the
    /// flags of a lock-set object), where this releases it again as the unique one.
    fn kept_or_free_released(&mut self, o: Operand, ty: TyId, free: vir::BlockId) {
        self.give_disposed_table(o.clone(), ty);
        let weak = self.cx.weak_capable(ty);
        self.release_of(o, ty, weak, |lw| lw.goto(free));
    }

    /// `Glue::ObjDrop` of such a class (module docs): its count reached 0.
    pub(super) fn kept_obj_drop_body(&mut self, obj: vir::Local, ty: TyId) {
        let p = Place::local(obj);
        let o = Operand::Copy(p.clone());
        let c = self.count_place(o.clone());
        // A hook that borrows `this` (it calls a method of it, or stores it, which raises the
        // count) gets no reference of its own: only the drop's.
        let n = match self.hook_takes_this(ty) {
            true => 2,
            false => 1,
        };
        // A lock-set object keeps `LOCAL` (a reader's own, rc.rs), not `STORED`, which its
        // releases count as part of the count: the object is no longer stored anywhere. A
        // released weakly held one has no flag left (`weakRelease` leaves count 1).
        let two = match self.cx.lock_counted(ty) {
            true => {
                let flags = super::super::rc::LOCAL;
                let f = Rvalue::Binary(
                    BinOp::BitAnd,
                    Operand::Copy(c.clone()),
                    cint(flags, Ty::U64),
                );
                let f = self.rvalue_temp(Ty::U64, f);
                self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, f, cint(n, Ty::U64)))
            }
            false => cint(n, Ty::U64),
        };
        self.assign(c, Rvalue::Use(two));
        // A hook that panics leaves the fields and the memory to the pad, as in any drop.
        let held = self.pads.popped.len();
        self.pads
            .popped
            .push(DropEntry::Disposing(p.clone(), ty, 0));
        self.call_dispose(o, ty);
        self.pads.popped.truncate(held);
        self.obj_drop_disposed_body(obj, ty);
    }

    /// Does the hook of class `ty` take `this` by value (and drop that reference)?
    fn hook_takes_this(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        let Some(m) = self.cx.dispose_of(d) else {
            return false;
        };
        let f = self.cx.fn_def(m);
        f.params
            .first()
            .is_some_and(|p| p.mode == velt_sema::hir::PassMode::Owned)
    }

    /// `kept_or_free` in place, for an object of `ty` exactly (a class with no subclass):
    /// what `drop_disposed` does after a `using` cleanup called the hook, without a call
    /// through the table when the hook kept the object (a pool taking it back each time).
    pub(super) fn kept_or_free_exact(&mut self, obj: Operand, ty: TyId) {
        let p = Place::local(self.copy_to_temp(obj, Ty::Ptr));
        let o = Operand::Copy(p.clone());
        if self.released(ty) {
            let (free, done) = (self.new_block(), self.new_block());
            self.kept_or_free_released(o.clone(), ty, free);
            self.goto(done);
            self.switch_to(free);
            self.call_glue(super::Glue::ObjDropDisposed, ty, vec![o]);
            self.goto(done);
            return self.switch_to(done);
        }
        let c = self.count_place(o.clone());
        let more = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, Operand::Copy(c.clone()), cint(1, Ty::U64)),
        );
        let (kept, free, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(more, kept, free);
        self.switch_to(kept);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, Operand::Copy(c), cint(1, Ty::U64)),
        );
        let c = self.count_place(o.clone());
        self.assign(c, Rvalue::Use(n));
        self.give_disposed_table(o.clone(), ty);
        self.goto(done);
        self.switch_to(free);
        self.call_glue(super::Glue::ObjDropDisposed, ty, vec![o]);
        self.goto(done);
        self.switch_to(done);
    }

    /// `kept_or_free_exact` in place for an object of class `ty` or one of its subclasses,
    /// when their tables link to their `Disposed` tables (`Cx::disposed_link_slot`; else false:
    /// the caller calls the glue): kept (its count above 1, a pool taking it back each time),
    /// its reference goes and it takes the table its own table links to (a `Disposed` table
    /// links to itself); the last reference calls the glue through the table, which frees it.
    pub(super) fn kept_or_free_classes(&mut self, obj: Operand, ty: TyId) -> bool {
        if self.released(ty) {
            return false;
        }
        let Some(slot) = self.cx.disposed_link(ty) else {
            return false;
        };
        let p = Place::local(self.copy_to_temp(obj, Ty::Ptr));
        let o = Operand::Copy(p.clone());
        let c = self.count_place(o.clone());
        let more = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, Operand::Copy(c.clone()), cint(1, Ty::U64)),
        );
        let (kept, free, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(more, kept, free);
        self.switch_to(kept);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, Operand::Copy(c), cint(1, Ty::U64)),
        );
        let c = self.count_place(o.clone());
        self.assign(c, Rvalue::Use(n));
        let vt = self.obj_vtable(o.clone(), ty);
        let disposed = self.dispatch(vt, slot);
        let oa = self.cx.obj_agg(ty);
        let op = self.operand_place(o.clone(), Ty::Ptr);
        let hdr = proj(&proj(&op, Proj::Deref(Ty::Agg(oa))), Proj::Field(0));
        self.assign(hdr, Rvalue::Use(disposed));
        self.goto(done);
        self.switch_to(free);
        let vt = self.obj_vtable(o.clone(), ty);
        let f = self.dispatch(vt, super::vtable::SLOT_DROP_DISPOSED);
        self.call_entry(f, vec![o], vec![Ty::Ptr], Ty::Unit);
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// The drop of object `obj` of such a class `ty` with no subclass, its count gone: its table
    /// is its class's or the `Disposed` one, so the drop calls the glue of the one it has
    /// directly (`ObjDropDisposed` or `ObjDrop`), not through the table. Through the table the
    /// call kept every such object on the heap: `velt_opt`'s `heap_sroa` makes a call through
    /// an object's table direct only when nothing but `new` stores the table (`devirt`), and a
    /// kept object gets the `Disposed` table later.
    pub(super) fn drop_kept_exact(&mut self, obj: Operand, ty: TyId) {
        let vt = self.obj_vtable(obj.clone(), ty);
        let table = self.vtable_addr(VtableKey::Disposed(ty));
        let disposed = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, vt, table));
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(disposed, yes, no);
        self.switch_to(yes);
        self.call_glue(super::Glue::ObjDropDisposed, ty, vec![obj.clone()]);
        self.goto(done);
        self.switch_to(no);
        self.call_glue(super::Glue::ObjDrop, ty, vec![obj]);
        self.goto(done);
        self.switch_to(done);
    }

    /// The object `o` of class `ty` gets its class's `VtableKey::Disposed` table.
    fn give_disposed_table(&mut self, o: Operand, ty: TyId) {
        let vt = self.vtable_addr(VtableKey::Disposed(ty));
        let oa = self.cx.obj_agg(ty);
        let op = self.operand_place(o, Ty::Ptr);
        let hdr = proj(&proj(&op, Proj::Deref(Ty::Agg(oa))), Proj::Field(0));
        self.assign(hdr, Rvalue::Use(vt));
    }

    /// The start of `Glue::ObjDropDisposed` of such a class (module docs): the object goes on
    /// to be freed when this holds its last reference (count 1, or 0 from a release); else
    /// this reference goes and the object keeps its `VtableKey::Disposed` table.
    pub(super) fn kept_or_free(&mut self, obj: vir::Local, ty: TyId) {
        let o = Operand::Copy(Place::local(obj));
        if self.released(ty) {
            let free = self.new_block();
            self.kept_or_free_released(o, ty, free);
            self.terminate(Terminator::Return(unit()));
            return self.switch_to(free);
        }
        let c = self.count_place(o.clone());
        let more = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, Operand::Copy(c.clone()), cint(1, Ty::U64)),
        );
        let (kept, free) = (self.new_block(), self.new_block());
        self.branch(more, kept, free);
        self.switch_to(kept);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, Operand::Copy(c), cint(1, Ty::U64)),
        );
        let c = self.count_place(o.clone());
        self.assign(c, Rvalue::Use(n));
        self.give_disposed_table(o, ty);
        self.terminate(Terminator::Return(unit()));
        self.switch_to(free);
    }
}
