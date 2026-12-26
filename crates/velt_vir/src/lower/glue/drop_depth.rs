//! Drops that can nest without bound (#543). A drop that can lead back to itself is bracketed:
//! it counts itself inline in this thread's drop state word, std's `STATE` in
//! std/lang/hooks/drop_queue.velt, which it reads and writes by name as a `ThreadLocal` lowers
//! (`velt_vir::tls::DROP_STATE_SLOT`), and past [`MAX_DEPTH`] nested drops it hands the value to std's queue
//! (`dropQueue`) instead; the outermost drop drains the queue (`dropDrain`) when it ends, so a
//! long chain never overflows the stack. The common case costs a thread-local load and store
//! before the drop and after it, and no call.
//!
//! - In the object drop of a class, each field that leads back to the class: through arrays,
//!   `Map`s, options, structs or other classes, or through drop glue chosen at run time
//!   (interfaces, classes with subclasses, promises). An empty array or a null field skips the
//!   bracket (the leaves of a tree pay nothing), and a queued field is moved to a heap box. A
//!   null field is a null pointer, or an option whose tag says null (`Side | null`).
//!   Self fields that `drop_chain.rs` walks in a loop do not count: a plain list or tree needs
//!   no bracket.
//! - In the drop of a struct value, each field that leads back to the struct's type (through
//!   an array, a class or an interface value), as in a class: a null field or an empty array
//!   skips the bracket, so a struct whose fields that lead back are null pays nothing. A
//!   queued field is moved to a heap box of its own (`Glue::QueuedDrop` drops and frees it):
//!   the value lives in a slot that is freed right after (an array's buffer).
//! - The drop of an enum value that leads back to its own type, as a whole (queued the same way).
//! - The drop of a boxed object type that leads back to itself (`interface Node { next?: Node
//!   }`): the bracket is in the branch that releases the last reference, and the box itself is
//!   queued, still holding that reference (`Glue::QueuedDrop` releases it again).
//! - The drop of the keys an object keeps that its type lacks (`Glue::ExtrasDrop`), as a whole.
//! - The drop of a closure env whose captures lead to a function value: every chain through
//!   closures passes through an env, so classes and structs need not count function values.

use rustc_hash::FxHashSet;

use velt_sema::hir::{TyId, TyKind};

use super::drop_chain::Chain;
use super::Glue;
use crate::lower::cint;
use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cfunc, unit, Cx, FnLower, Work};
use crate::tls::TlsCall;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Nested bracketed drops before the next one is queued. A level is a few small frames of drop
/// glue (plus whatever a `[Symbol.dispose]()` calls), so this stays far below the smallest stack
/// a program runs on (1 MiB: the main thread on Windows; WebAssembly modules are linked with
/// 8 MiB). Small in unit tests, so that the interpreter's short chains already queue.
const MAX_DEPTH: i128 = if cfg!(test) { 4 } else { 128 };
/// The state word's bit for "something was queued" (drop_queue.velt's `QUEUED`).
const QUEUED: i128 = 1 << 30;
/// The state word's depth bits.
const DEPTH: i128 = QUEUED - 1;
/// The state word's `velt_tls_*` call: its value (`get`) or a new one (`set`).
fn state_call(set: bool) -> TlsCall {
    let id = crate::tls::stable_id(crate::tls::DROP_STATE_SLOT);
    let (bits, init) = (32, 0);
    match set {
        true => TlsCall::Set { id, bits, init },
        false => TlsCall::Get { id, bits, init },
    }
}

impl Cx<'_> {
    /// Can dropping field `f` (of type `t`) of a class `ty` object nest another drop of a `ty`
    /// object (or run glue chosen at run time), other than through the self fields `chain`
    /// loops over?
    pub(super) fn field_drop_reenters(
        &mut self,
        ty: TyId,
        f: u32,
        t: TyId,
        chain: Option<&Chain>,
    ) -> bool {
        !chain.is_some_and(|c| c.loops_over(f))
            && self.leads_to(t, Some(ty), false, &mut FxHashSet::default())
    }

    /// Can dropping a struct, enum or object type value of `ty` nest another drop of a `ty`
    /// value?
    fn value_drop_reenters(&mut self, ty: TyId) -> bool {
        if self.is_class(ty) || !matches!(self.kind(ty), TyKind::Adt(..)) {
            return false;
        }
        let parts = self.part_types(ty);
        let mut seen = FxHashSet::default();
        parts
            .into_iter()
            .any(|p| self.leads_to(p, Some(ty), false, &mut seen))
    }

    /// Can dropping part `t` of a struct value of `ty` nest another drop of a `ty` value (or
    /// run glue chosen at run time)?
    fn part_drop_reenters(&mut self, ty: TyId, t: TyId) -> bool {
        self.leads_to(t, Some(ty), false, &mut FxHashSet::default())
    }

    /// Can dropping a value of `t` run drop glue chosen at run time, a function value's
    /// included?
    pub(in crate::lower) fn drop_runs_unknown(&mut self, t: TyId) -> bool {
        self.leads_to(t, None, true, &mut FxHashSet::default())
    }

    /// Does the drop of `t` reach a value of type `target`, or drop glue chosen at run time
    /// (with `fns`, a function value's as well)?
    fn leads_to(
        &mut self,
        t: TyId,
        target: Option<TyId>,
        fns: bool,
        seen: &mut FxHashSet<TyId>,
    ) -> bool {
        if Some(t) == target {
            return true;
        }
        if !self.needs_drop(t) || !seen.insert(t) {
            return false;
        }
        // What an error keeps of a `cause`, in a program that gives none: it refers to nothing.
        if matches!(self.kind(t), TyKind::Adt(d, _) if self.no_cause(d)) {
            return false;
        }
        // The kept keys of an object: their own drop is bracketed (`Glue::ExtrasDrop`), so an
        // object without any drops as one of a type that keeps none.
        if !fns && self.is_extra_keys(t) {
            return false;
        }
        match self.kind(t) {
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => {
                self.leads_to(e, target, fns, seen)
            }
            TyKind::Map(k, v) => {
                self.leads_to(k, target, fns, seen) || self.leads_to(v, target, fns, seen)
            }
            TyKind::FnPtr { .. } | TyKind::Closure(_) => fns,
            TyKind::Dyn(..) | TyKind::Promise(..) => true,
            // A class with subclasses drops through its vtable: any subclass's fields.
            TyKind::Adt(d, _) if self.is_class(t) && self.has_header(d) => true,
            // A weak field drops no object (weak_fields.rs).
            TyKind::Adt(..) if self.is_class(t) => {
                let tys = self.adt_edge_tys(t);
                tys.into_iter().any(|f| self.leads_to(f, target, fns, seen))
            }
            TyKind::Adt(..) | TyKind::Tuple(_) | TyKind::Result(..) => {
                let parts = self.part_types(t);
                parts
                    .into_iter()
                    .any(|p| self.leads_to(p, target, fns, seen))
            }
            _ => false,
        }
    }
}

impl FnLower<'_, '_> {
    /// A bracketed drop (module docs): `body` drops the value, unless the thread is
    /// [`MAX_DEPTH`] drops deep, in which case `queue` hands it to std's queue instead. Either
    /// way, code continues after it.
    pub(super) fn bracket(&mut self, queue: impl FnOnce(&mut Self), body: impl FnOnce(&mut Self)) {
        let n = self.tls_call(state_call(false), vec![]);
        let depth = self.rvalue_temp(
            Ty::U32,
            Rvalue::Binary(BinOp::BitAnd, n.clone(), cint(DEPTH, Ty::U32)),
        );
        let deep = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ge, depth, cint(MAX_DEPTH, Ty::U32)),
        );
        let (queued, run, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(deep, queued, run);
        self.switch_to(queued);
        queue(self);
        self.goto(join);
        self.switch_to(run);
        let up = self.rvalue_temp(Ty::U32, Rvalue::Binary(BinOp::Add, n, cint(1, Ty::U32)));
        self.tls_call(state_call(true), vec![up]);
        body(self);
        // Nested drops leave the depth as they found it, but may have set the queued bit.
        let now = self.tls_call(state_call(false), vec![]);
        let m = self.rvalue_temp(Ty::U32, Rvalue::Binary(BinOp::Sub, now, cint(1, Ty::U32)));
        self.tls_call(state_call(true), vec![m.clone()]);
        let drain = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, m, cint(QUEUED, Ty::U32)),
        );
        self.when(drain, join);
        hooks::drop_drain(self).emit(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// Hand the value `value` (a pointer: a heap box, or an object with its last reference) to
    /// std's queue, which drops it with the drop function `glue` when the outermost drop ends.
    fn queue_drop(&mut self, value: Operand, glue: Operand) {
        let (value, glue) = (self.as_usize(value), self.as_usize(glue));
        hooks::drop_queue(self, ty::USize::arg(value), ty::USize::arg(glue)).emit(self);
    }

    /// A bracketed drop of the heap object `obj` (a closure env with its last reference), which
    /// the drop function `glue` drops if it is queued (as it is).
    pub(in crate::lower) fn bracket_object(
        &mut self,
        obj: Operand,
        glue: Operand,
        body: impl FnOnce(&mut Self),
    ) {
        self.bracket(|lw| lw.queue_drop(obj, glue), body);
    }

    /// Drop field `fp` (of type `t`) of an object or struct value being dropped, bracketed: an
    /// empty array drops at once, a null pointer or option drops nothing, anything else may be
    /// queued (moved to a heap box).
    pub(super) fn drop_field_bracketed(&mut self, fp: Place, t: TyId) {
        let join = self.new_block();
        if self.cx.ty(t) == Ty::Ptr {
            let v = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(fp.clone())));
            let nn = self.non_null(v);
            self.when(nn, join);
            // An object an object's extra keys are in (extra_tags.rs) brackets its own drop.
            if let TyKind::Option(e, _) = self.cx.kind(t) {
                self.extras_split((&fp, e), join, |lw, src, _, any| lw.drop_glue(src, any));
            }
        } else if matches!(self.cx.kind(t), TyKind::Option(..)) {
            // Tag and value (an interface value, a function, a struct): a null one drops nothing.
            let some = self.option_is_some(&fp, t);
            self.when(some, join);
        } else if matches!(self.cx.kind(t), TyKind::Array(_)) {
            let len = Operand::Copy(proj(&fp, Proj::Field(1)));
            let some = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, len, cint(0, Ty::U64)));
            let (empty, full) = (self.new_block(), self.new_block());
            self.branch(some, full, empty);
            self.switch_to(empty);
            self.drop_glue(fp.clone(), t);
            self.goto(join);
            self.switch_to(full);
        }
        let at = fp.clone();
        self.bracket(|lw| lw.queue_value(at, t), |lw| lw.drop_glue(fp, t));
        self.goto(join);
        self.switch_to(join);
    }

    /// The `Glue::Drop` body of `ty` for the value at `*p`, bracketed when it can nest.
    pub(super) fn drop_body(&mut self, p: vir::Local, ty: TyId) {
        let place = self.deref_param(p, ty);
        let proxy = self.cx.proxiable(ty).then(|| {
            let done = self.new_block();
            self.proxy_drop_split(&place, done);
            done
        });
        if self.any_array_in_loop(ty) {
            self.drop_any_array(&place, ty);
        } else if !self.cx.value_drop_reenters(ty) {
            self.drop_expand(&place, ty);
        } else if self.cx.boxed(ty) {
            self.drop_boxed_bracketed(&place, ty);
        } else if !self.is_enum(ty) {
            self.drop_struct_bracketed(&place, ty);
        } else {
            let at = place.clone();
            self.bracket(|lw| lw.queue_value(at, ty), |lw| lw.drop_expand(&place, ty));
        }
        if let Some(done) = proxy {
            self.goto(done);
            self.switch_to(done);
        }
        self.terminate(Terminator::Return(unit()));
    }

    /// The drop of the struct `ty` value at `place`, one field after the other
    /// (`[Symbol.dispose]()` first), each bracketed when it can lead back to a `ty` value: a null
    /// or empty field drops without the bracket.
    fn drop_struct_bracketed(&mut self, place: &Place, ty: TyId) {
        self.before_parts_drop(place, ty);
        let tys = self.cx.part_types(ty);
        for (i, t) in tys.into_iter().enumerate() {
            if !self.cx.needs_drop(t) {
                continue;
            }
            let fp = self.field_place(place, ty, i as u32);
            if self.cx.part_drop_reenters(ty, t) {
                self.drop_field_bracketed(fp, t);
            } else {
                self.drop_glue(fp, t);
            }
        }
    }

    /// The drop of the boxed `ty` value at `place` (the box pointer), bracketed in the branch
    /// that releases the last reference: a queued box keeps that reference
    /// (`Glue::QueuedDrop` releases it again).
    fn drop_boxed_bracketed(&mut self, place: &Place, ty: TyId) {
        let payload = self.cx.payload_ty(ty);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        let pp = self.operand_place(p.clone(), Ty::Ptr);
        let value = proj(&pp, Proj::Deref(payload));
        // Run by std's queue inside this bracket, on this thread: in this function's mode.
        let glue = cfunc(
            self.cx
                .func_direct(Work::Glue(Glue::QueuedDrop, ty), self.mode),
        );
        let q = p.clone();
        let weak = self.cx.weak_capable(ty);
        self.release_of(p, ty, weak, |lw| {
            let boxed = q.clone();
            lw.bracket(
                |lw| lw.queue_drop(boxed, glue),
                |lw| {
                    if lw.cx.tracked_class(ty) {
                        return lw.drop_box_apart(q, ty);
                    }
                    lw.drop_inline(&value, ty);
                    lw.box_free(q, payload, ty);
                },
            );
        });
        self.goto(done);
        self.switch_to(done);
    }

    /// Queue the `ty` value at `place`: a boxed value is its box pointer (its reference moves
    /// to the queue); any other value moves to a heap box of its own.
    pub(super) fn queue_value(&mut self, place: Place, ty: TyId) {
        // Run by std's queue inside this bracket, on this thread: in this function's mode.
        let glue = cfunc(
            self.cx
                .func_direct(Work::Glue(Glue::QueuedDrop, ty), self.mode),
        );
        if self.cx.boxed(ty) {
            let b = Operand::Copy(place);
            return self.queue_drop(b, glue);
        }
        let vt = self.cx.ty(ty);
        let b = self.alloc(vt);
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        self.assign(
            proj(&bp, Proj::Deref(vt)),
            Rvalue::Use(Operand::Copy(place)),
        );
        self.queue_drop(b, glue);
    }

    /// `Glue::QueuedDrop`: drop the `ty` value in the heap box `b` and free the box; for a
    /// boxed type, `b` is the value itself (a box with its last reference).
    pub(super) fn queued_drop_body(&mut self, b: vir::Local, ty: TyId) {
        if self.cx.boxed(ty) {
            self.drop_glue(Place::local(b), ty);
            self.terminate(Terminator::Return(unit()));
            return;
        }
        // Moved out and the box freed first: a drop that panics (a `[Symbol.dispose]()` caught by
        // `catchPanic`) leaves nothing of this frame's behind.
        let place = self.deref_param(b, ty);
        let vt = self.cx.ty(ty);
        let v = Place::local(self.temp(vt));
        self.assign(v.clone(), Rvalue::Use(Operand::Copy(place)));
        self.free(Operand::Copy(Place::local(b)), vt);
        self.drop_glue(v, ty);
        self.terminate(Terminator::Return(unit()));
    }
}
