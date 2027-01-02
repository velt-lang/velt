//! Trace glue through values whose static type does not say what they hold (#3119 step 3,
//! docs/internals/design/cycles.md): a class with a vtable, whose object may be any class of
//! its hierarchy with fields the static type lacks, and an interface value.
//!
//! - **Classes with a vtable.** Each built class's table has its own trace glue in
//!   `SLOT_TRACE` (`Glue::ObjTrace`, the walk of exactly its fields), put there in a program
//!   with weak references, with the cycle collector or whose trace glue looks into closures, when the
//!   class refers to anything the walk visits.
//!   Of a class the collector tracks the slot has the descriptor, whose first word is that glue, and
//!   an object of it is visited with its own class's glue, which the collector knows it by. The glue of a
//!   value of such a class, counted or not, dispatches on the object's table. A class table
//!   never holds the slot's other use (a value struct's `BitsEq`, in interface tables only).
//! - **Interface values.** An interface table has no free slot (a value struct's uses them),
//!   so the glue compares the value's table with those of the implementations the program
//!   built (`Boxing::iface_traced`), as the trace glue of a function value compares
//!   drop entries (trace_env.rs). It visits the data pointer of a counted object with that type's
//!   glue. Any other value (an object literal of methods, an object of a class that nothing shares) is in
//!   a box of the interface value's own, or is its own: what it refers to is visited as the interface
//!   value's. Where interface values share such a box it has a count (any_borrowed.rs): with more than one
//!   the box is visited itself, as a block, so that what it refers to is accounted for once. A table that
//!   matches none is left out: a leak at worst, never a free of something live.

use velt_sema::hir::{DefId, TyId};

use super::vtable::{VtableKey, SLOT_TRACE};
use crate::lower::operand::proj;
use crate::lower::{cfunc, cint, unit, FnLower, Glue, Work};
use crate::vir::{self, BinOp, BlockId, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Body of `Glue::ObjTrace`: the fields of an object of exactly the class `ty`.
    pub(super) fn obj_trace_body(
        &mut self,
        obj: vir::Local,
        visit: vir::Local,
        cx: vir::Local,
        ty: TyId,
    ) {
        self.trace_class_fields(&Place::local(obj), ty, (visit, cx));
        self.terminate(Terminator::Return(unit()));
    }

    /// The object `obj` (non-null) of a class `ty` with a vtable: the trace glue its table has
    /// for its own class, called with it (none: it refers to nothing the walk visits).
    pub(super) fn trace_by_table(&mut self, obj: Operand, ty: TyId, tv: (vir::Local, vir::Local)) {
        if !self.cx.object_refers(ty) {
            return;
        }
        let f = self.table_trace(obj.clone(), ty);
        let done = self.new_block();
        let nn = self.non_null(f.clone());
        self.when(nn, done);
        let args = vec![
            obj,
            Operand::Copy(Place::local(tv.0)),
            Operand::Copy(Place::local(tv.1)),
        ];
        self.call_entry(f, args, vec![Ty::Ptr; 3], Ty::Unit);
        self.goto(done);
        self.switch_to(done);
    }

    /// The trace glue the table of the object `obj` (non-null) of a class `ty` with a vtable has for
    /// its own class; null: none.
    fn table_trace(&mut self, obj: Operand, ty: TyId) -> Operand {
        let vt = self.obj_vtable(obj, ty);
        let f = self.dispatch(vt, SLOT_TRACE);
        match self.cx.tracked_class(ty) {
            true => self.first_word(f),
            false => f,
        }
    }

    fn first_word(&mut self, at: Operand) -> Operand {
        let first = proj(&self.operand_place(at, Ty::Ptr), Proj::Deref(Ty::Ptr));
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(first)))
    }

    /// The object `data` a dynamic value holds, whose `any` table's weak word is `word`: one of a
    /// tracked class with a table (`WeakSlot::Table`) is visited with its own class's glue, then on
    /// at `done`; any other falls through. Every object of such a class starts with its table.
    pub(in crate::lower) fn visit_by_table(
        &mut self,
        word: Operand,
        data: Operand,
        tv: (Local, Local),
        done: BlockId,
    ) {
        let is = Rvalue::Binary(BinOp::Eq, word, cint(2, Ty::Ptr));
        let is = self.rvalue_temp(Ty::Bool, is);
        let (tabled, other) = (self.new_block(), self.new_block());
        self.branch(is, tabled, other);
        self.switch_to(tabled);
        let table = self.first_word(data.clone());
        let desc = self.dispatch(table, SLOT_TRACE);
        let tf = self.first_word(desc);
        self.call_visit(tv, data, tf);
        self.goto(done);
        self.switch_to(other);
    }

    /// The glue to visit the object `obj` (non-null) of the counted type `ty` with: its type's, or of
    /// a tracked class with a vtable its own class's.
    pub(super) fn visit_glue(&mut self, obj: Operand, ty: TyId) -> Operand {
        match self.cx.is_class(ty) && !self.cx.traceable(ty) && self.cx.tracked_class(ty) {
            true => self.table_trace(obj, ty),
            false => self.trace_fn(ty),
        }
    }

    /// The descriptor of the object `obj` of the tracked class `ty`: its class's, or with a vtable
    /// the one its table has.
    pub(in crate::lower) fn cycle_desc_of(&mut self, obj: Operand, ty: TyId) -> Operand {
        if self.cx.traceable(ty) {
            let desc = self.cx.cycle_desc(ty);
            return super::static_addr(desc);
        }
        let vt = self.obj_vtable(obj, ty);
        self.dispatch(vt, SLOT_TRACE)
    }

    /// The interface value of interface `iface` at `place`: its object, visited with its class's
    /// glue when its table is one the program built for a class (module docs).
    pub(super) fn trace_iface(&mut self, place: Place, iface: DefId, tv: (vir::Local, vir::Local)) {
        let mut cands = self.cx.iface_counted(None, iface);
        let mut boxed = self.cx.iface_boxed(None, iface);
        boxed.retain(|&(_, c)| self.cx.refers(c));
        if cands.is_empty() && boxed.is_empty() {
            return;
        }
        // By name: a generic implementation has a table for each of its types, whose ids follow the order the
        // check met them in, which another way to load std changes.
        for tables in [&mut cands, &mut boxed] {
            tables.sort_by_cached_key(|&(index, c)| (index, self.cx.type_key(c), c.0));
        }
        let data = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&place, Proj::Field(0)))),
        );
        let table = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&place, Proj::Field(1)))),
        );
        let done = self.new_block();
        let nn = self.non_null(table.clone());
        self.when(nn, done);
        for (index, c) in cands {
            let want = self.vtable_addr(VtableKey::Impl(index, c));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let tf = self.visit_glue(data.clone(), c);
            self.call_visit(tv, data.clone(), tf);
            self.goto(done);
            self.switch_to(no);
        }
        for (index, c) in boxed {
            let want = self.vtable_addr(VtableKey::Impl(index, c));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            self.trace_iface_box(&place, data.clone(), c, tv, done);
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// What the value of the uncounted type `c` refers to, which the interface value at `place` with the data
    /// pointer `data` holds; on to `done` where others share its box.
    fn trace_iface_box(
        &mut self,
        place: &Place,
        data: Operand,
        c: TyId,
        tv: (vir::Local, vir::Local),
        done: BlockId,
    ) {
        if self.cx.is_class(c) {
            return self.trace_value(proj(place, Proj::Field(0)), c, tv);
        }
        if self.cx.shared_dyn_box(c) {
            let count = Operand::Copy(self.count_place(data.clone()));
            let own = Rvalue::Binary(BinOp::Eq, count, cint(1, Ty::U64));
            let own = self.rvalue_temp(Ty::Bool, own);
            let (inside, shared) = (self.new_block(), self.new_block());
            self.branch(own, inside, shared);
            self.switch_to(shared);
            // The weak core knows no such block.
            if !self.cx.weak_graph() {
                let glue = cfunc(self.cx.func(Work::Glue(Glue::TraceIn, c)));
                self.call_visit(tv, data.clone(), glue);
            }
            self.goto(done);
            self.switch_to(inside);
        }
        let vt = self.cx.ty(c);
        let held = proj(&self.operand_place(data, Ty::Ptr), Proj::Deref(vt));
        self.trace_value(held, c, tv);
    }
}
