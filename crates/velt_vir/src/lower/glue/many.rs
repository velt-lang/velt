//! Many-threads check glue (`ManyCheck`, lower/transfer.rs `many_check`): a value that becomes
//! reachable from several threads at once — put in `shared(x)`, or captured by an HTTP
//! handler, whose requests run concurrently — must not hold a function value that captured a
//! resource without `clone()`. Each call of such a function shares the capture with the call
//! (async_fn/ctor.rs `take_capture`), and calls from several threads would update its count
//! concurrently. The glue walks the value and panics on one; values that cannot reach a
//! function or interface value are not walked.
//!
//! Function values and interface values are checked through the entries they carry: an
//! environment's transfer entry and the `SLOT_TRANSFER` vtable entry, called with the pointer
//! tagged (the low bit set for the plain walk, other bits for the strict and the scoped walk,
//! [`FnLower::tagged`]): in that mode the entry checks instead of transferring and returns the
//! pointer untagged ([`FnLower::check_if_tagged`]).
//!
//! The strict walk, for a function in `shared(...)`, also panics on what a call's copy of the
//! captures would lose: a closure that changes or shares what it captured, a lock or an `Atomic`
//! held by value, and a class whose `clone()` may change its object, which every call would run on
//! one object at once. A `Mutex` around the function needs none of that: the calls run one at a
//! time. It is generated apart (`Glue::ManyCheckStrict`, [`FnLower::many_strict`]), and an entry
//! knows it by the pointer's other tag, in a program with a function in `shared(...)` only.
//!
//! The strict walk goes through an object once, so a cycle ends: it is a transfer scope with nothing
//! copied (std's transfer map), each object it reaches recorded as its own copy. It runs no user
//! code and is never inside a transfer (the glue that transfers runs user code only with the
//! transfer suspended, and a caught panic forgets what it left open), so its scope has only its own
//! objects, and its `end` only forgets them. It ends the scope before it panics. The plain walk runs
//! at every `Mutex.with` and has no scope.
//!
//! So that the plain walk stays cheap and still ends (#2438), it counts the objects it enters whose
//! type can lead back to itself (`Cx::walk_reenters`: every way it could go on without end passes
//! one) in this thread's `VISITS` (std/lang/hooks/many_walk.velt, read and written inline by name),
//! and enters none past [`VISIT_BUDGET`]: a value that holds a cycle, which it would walk forever, or
//! a long list, which would take a call per object, uses the budget up. The root then walks the
//! value again with the scoped walk: the plain walk's checks, with the strict walk's scope, so it
//! enters each object once, and with a work list for what it reaches, so it needs no stack per
//! level: where the plain walk calls an object's entry, it hands the entry and the object to
//! std's list (`manyPush`), which the root runs (`manyDrain`). Its panics give the list up first.
//! Only a program with a plain walk counts ([`Boxing::cycle_walks`](crate::lower::boxing)); the
//! entries of such a program have the scoped walk too, known by the pointer's tag.

use velt_sema::hir::{TyId, TyKind};

use super::{Glue, SLOT_TRANSFER};
use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, unit, FnLower, Work};
use crate::tls::TlsCall;
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The tags of a pointer given to an entry for the strict walk and for the scoped walk, in place
/// of the plain walk's low bit (module docs). Objects are aligned to 8.
const STRICT_TAG: i128 = 4;
const SCOPED_TAG: i128 = 2;

/// The objects the plain walk enters, and how many of them it may be inside at once, before it
/// gives up and the scoped walk starts again from the root (module docs). The visits bound what a
/// value that branches back on itself costs; the depth the stack: each level is a few small frames,
/// so 1,024 stays far below the smallest stack a program runs on (1 MiB: the main thread on
/// Windows). A list's own field is walked in a loop (`walk_tail`), at no depth. Small in unit
/// tests, so that short chains already take the scoped walk.
const VISIT_BUDGET: i128 = if cfg!(test) { 4 } else { 65_536 };
const DEPTH_BUDGET: i128 = if cfg!(test) { 4 } else { 1_024 };
/// The `VISITS` word: the visits in its low 32 bits, the depth above, and [`GAVE_UP`].
const DEPTH_ONE: i128 = 1 << 32;
/// The `VISITS` word's bit: the walk gave up (every entry after returns at once).
const GAVE_UP: i128 = 1 << 63;

/// The `VISITS` word's `velt_tls_*` call: its value (`get`) or a new one (`set`).
fn visits_call(set: bool) -> TlsCall {
    let id = crate::tls::stable_id(crate::tls::MANY_VISITS_SLOT);
    let (bits, init) = (64, 0);
    match set {
        true => TlsCall::Set { id, bits, init },
        false => TlsCall::Get { id, bits, init },
    }
}

impl FnLower<'_, '_> {
    pub(super) fn many_check_body(&mut self, p: vir::Local, ty: TyId) {
        let place = self.deref_param(p, ty);
        if self.cx.proxiable(ty) {
            // A typed proxy: its `Proxy` object is checked, as an `any` holding it would be.
            let done = self.new_block();
            self.proxy_glue_split(&place, done, |lw, up, pty| lw.many_check(up, pty));
            self.many_check_expand(&place, ty);
            self.goto(done);
            self.switch_to(done);
            self.terminate(Terminator::Return(unit()));
            return;
        }
        self.many_check_expand(&place, ty);
        self.terminate(Terminator::Return(unit()));
    }

    /// Stop the program with `msg` from inside a walk (module docs).
    pub(super) fn walk_panic(&mut self, msg: &str) {
        self.end_walk_scope();
        self.panic_msg(msg);
    }

    /// The strict or scoped walk's scope ends (module docs); the scoped walk's work list goes.
    pub(super) fn end_walk_scope(&mut self) {
        if self.many_scoped {
            hooks::many_abort(self, Construct::Transfer).emit(self);
        }
        if self.many_strict || self.many_scoped {
            self.xfer_end();
        }
    }

    /// In the strict walk: panic with `msg`.
    pub(super) fn panic_if_strict(&mut self, msg: &str) {
        if self.many_strict {
            self.walk_panic(msg);
        }
    }

    /// Continue only the first time this walk reaches the object at `p`; otherwise go to `done`.
    fn walk_first(&mut self, p: Operand, done: vir::BlockId) {
        if !self.many_strict && !self.many_scoped {
            return;
        }
        let found = self.temp(Ty::Ptr);
        self.xfer_find(p.clone(), Place::local(found));
        let bits = self.cast_to(Operand::Copy(Place::local(found)), Ty::Ptr, Ty::U64);
        // Null: not reached yet. 1: outside a scope, nothing to remember.
        let first = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, bits, cint(1, Ty::U64)));
        self.when(first, done);
        self.xfer_record(p.clone(), p);
    }

    /// The panic of the strict walk for a value of `ty` itself, a lock or an `Atomic`, or a resource
    /// that isn't a class.
    fn panic_if_strict_held(&mut self, ty: TyId) {
        if !self.many_strict {
            return;
        }
        let name = self.cx.type_name(ty);
        match self.cx.kind(ty) {
            TyKind::Adt(d, _) if crate::lower::atomic::is_atomic(self.cx, d) => self.walk_panic(&format!(
                "a function that captured an `{name}` by value is in `shared(...)`: each call would change an `Atomic` of its own, so the change would be lost; keep the value in a `shared(...)`"
            )),
            _ if self.cx.is_lock(ty) => self.walk_panic(&format!(
                "a function that captured a `{name}` by value is in `shared(...)`: each call would have a lock of its own; share the lock: `shared(new {name}(…))`"
            )),
            _ if !self.cx.is_class(ty) => self.panic_if_uncopyable(ty),
            _ => {}
        }
    }

    /// In the strict walk, a resource no call's copy can be made of: panic where the function is put
    /// in `shared(...)`, not at every call.
    fn panic_if_uncopyable(&mut self, ty: TyId) {
        if self.cx.uncopyable(ty) {
            let why = self.uncopyable_why(ty);
            let name = self.cx.type_name(ty);
            self.walk_panic(&format!(
                "a function that captured a `{name}` is in `shared(...)`: each call runs on a copy of what it captured, and {why}"
            ));
        }
    }

    /// The panics of the strict walk for the object at `obj` of class `ty` (module docs).
    pub(super) fn panic_if_strict_object(&mut self, obj: &Place, ty: TyId) {
        if !self.many_strict {
            return;
        }
        let name = self.cx.type_name(ty);
        if self.cx.clone_may_change(ty) {
            self.walk_panic(&format!(
                "a function that captured a `{name}` is in `shared(...)`: calls from several threads would run its `clone()` on the same object at once; put the function in a `Mutex`"
            ));
        }
        self.panic_if_uncopyable(ty);
        if self.cx.is_regexp(ty) {
            self.panic_if_regexp_moves(obj, ty);
        }
    }

    /// A `g` or `y` regex changes its `lastIndex` as it matches, which a call's copy would lose.
    fn panic_if_regexp_moves(&mut self, obj: &Place, ty: TyId) {
        for flag in ["global", "sticky"] {
            let Some(i) = self.cx.field_index(ty, flag) else {
                continue;
            };
            let set = Operand::Copy(self.field_place(obj, ty, i));
            let done = self.new_block();
            self.when(set, done);
            self.walk_panic(
                "a function that captured a `g` or `y` `RegExp` is in `shared(...)`: each call runs on a copy of what it captured, so the change to its `lastIndex` would be lost; make the regex inside the function, or put the function in a `Mutex`",
            );
            self.goto(done);
            self.switch_to(done);
        }
    }

    fn many_check_expand(&mut self, place: &Place, ty: TyId) {
        self.panic_if_strict_held(ty);
        if self.cx.boxed(ty) {
            return self.many_check_boxed(place, ty);
        }
        match self.cx.kind(ty) {
            TyKind::Adt(d, _) if self.cx.is_class(ty) => {
                let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
                let done = self.new_block();
                self.extras_split((place, ty), done, |lw, src, _, any| lw.many_check(src, any));
                let nn = self.non_null(obj.clone());
                self.when(nn, done);
                self.walk_first(obj.clone(), done);
                let tagged = self.tagged(obj.clone());
                if self.cx.has_header(d) {
                    let vt = self.obj_vtable(obj, ty);
                    let f = self.dispatch_class_glue(vt, SLOT_TRANSFER, ty);
                    self.walk_enter(f, tagged);
                } else if self.many_scoped {
                    let f = self
                        .cx
                        .func_direct(Work::Glue(Glue::ObjTransfer, ty), self.mode);
                    self.walk_enter(Operand::Const(Const::Func(f), Ty::Ptr), tagged);
                } else {
                    self.call_glue(Glue::ObjTransfer, ty, vec![tagged]);
                }
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Adt(..) if self.is_enum(ty) => self.many_check_variants(place, ty),
            TyKind::Result(..) => self.many_check_variants(place, ty),
            TyKind::Adt(..) | TyKind::Tuple(_) => {
                for (i, t) in self.cx.part_types(ty).into_iter().enumerate() {
                    if !self.cx.is_unit(t) {
                        let fp = self.field_place(place, ty, i as u32);
                        self.many_check(fp, t);
                    }
                }
            }
            TyKind::Option(e, _) => self.many_check_option(place, ty, e),
            TyKind::Array(e) => self.many_check_elems(place, e),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => self.many_check_closure(place),
            TyKind::Dyn(..) if self.cx.has_proxies() => {
                self.note_dyn_glue(SLOT_TRANSFER, ty);
                let data = proj(place, Proj::Field(0));
                self.proxy_dyn_data(
                    &data,
                    |lw, up, pty| lw.many_check(up, pty),
                    |lw| lw.many_check_dyn(place),
                );
            }
            TyKind::Dyn(..) => {
                self.note_dyn_glue(SLOT_TRANSFER, ty);
                self.many_check_dyn(place)
            }
            _ => {}
        }
    }

    /// The interface value at `place`, checked through its table's `SLOT_TRANSFER` entry.
    fn many_check_dyn(&mut self, place: &Place) {
        let vt = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(place, Proj::Field(1)))),
        );
        let done = self.new_block();
        let nn = self.non_null(vt.clone());
        self.when(nn, done);
        let data = Operand::Copy(proj(place, Proj::Field(0)));
        let tagged = self.tagged(data);
        let f = self.dispatch(vt, SLOT_TRANSFER);
        self.call_entry(f, vec![tagged], vec![Ty::Ptr], Ty::Ptr);
        self.goto(done);
        self.switch_to(done);
    }

    fn many_check_boxed(&mut self, place: &Place, ty: TyId) {
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let done = self.new_block();
        let nn = self.non_null(p.clone());
        self.when(nn, done);
        if !self.many_strict {
            // A box can be part of a cycle or a long chain as an object can (module docs).
            self.walk_first(p.clone(), done);
            let reenters = self.cx.walk_reenters(ty);
            self.walk_visit(reenters, done);
        }
        if self.many_scoped {
            let f = self
                .cx
                .func_direct(Work::Glue(Glue::ManyBoxScoped, ty), self.mode);
            self.walk_enter(Operand::Const(Const::Func(f), Ty::Ptr), p);
        } else {
            self.many_check_payload(p, ty);
            let reenters = !self.many_strict && self.cx.walk_reenters(ty);
            self.walk_leave(reenters);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// `Glue::ManyBoxScoped` of the boxed type `ty`: the scoped walk's check of the contents of
    /// the box `b`, which it returns (an entry the work list calls).
    pub(super) fn many_box_scoped_body(&mut self, b: vir::Local, ty: TyId) {
        self.many_scoped = true;
        self.many_check_payload(Operand::Copy(Place::local(b)), ty);
        self.terminate(Terminator::Return(Operand::Copy(Place::local(b))));
    }

    /// The contents of the box `p` (not null) of the boxed type `ty`, checked.
    fn many_check_payload(&mut self, p: Operand, ty: TyId) {
        let payload = self.cx.payload_ty(ty);
        let pp = self.operand_place(p, Ty::Ptr);
        let value = proj(&pp, Proj::Deref(payload));
        match self.cx.kind(ty) {
            TyKind::Array(e) => self.many_check_elems(&value, e),
            _ => {
                for (i, t) in self.cx.part_types(ty).into_iter().enumerate() {
                    if !self.cx.is_unit(t) {
                        let f = Proj::Field(self.cx.vir_field(ty, i as u32));
                        self.many_check(proj(&value, f), t);
                    }
                }
            }
        }
    }

    /// Does the walk being generated count (module docs): the plain walk of a program that does,
    /// at an object whose type can lead back to itself (`reenters`)?
    fn walk_counts(&self, reenters: bool) -> bool {
        !self.many_strict && !self.many_scoped && reenters && self.cx.boxing.cycle_walks.get()
    }

    /// Where [`walk_counts`](Self::walk_counts): enter an object (one visit, one level deeper),
    /// or, past either budget or once the walk gave up, go to `done` without it.
    fn walk_visit(&mut self, reenters: bool, done: vir::BlockId) {
        if !self.walk_counts(reenters) {
            return;
        }
        let w = self.tls_call(visits_call(false), vec![]);
        let up = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Add, w, cint(DEPTH_ONE + 1, Ty::U64)),
        );
        let visits = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, up.clone(), cint(DEPTH_ONE - 1, Ty::U64)),
        );
        let depth = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::UShr, up.clone(), cint(32, Ty::U64)),
        );
        // The depth bits of a walk that gave up have its top bit: past the budget too.
        let over = self.new_block();
        let v_ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Le, visits, cint(VISIT_BUDGET, Ty::U64)),
        );
        let next = self.new_block();
        self.branch(v_ok, next, over);
        self.switch_to(next);
        let d_ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Le, depth, cint(DEPTH_BUDGET, Ty::U64)),
        );
        let go = self.new_block();
        self.branch(d_ok, go, over);
        self.switch_to(over);
        // Gave up: marked, so the root takes the scoped walk; the levels open stay counted, and
        // each leaves as it ends, which never reaches the mark.
        let w = self.tls_call(visits_call(false), vec![]);
        let marked = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitOr, w, cint(GAVE_UP, Ty::U64)),
        );
        self.tls_call(visits_call(true), vec![marked]);
        self.goto(done);
        self.switch_to(go);
        self.tls_call(visits_call(true), vec![up]);
    }

    /// The end of what [`walk_visit`](Self::walk_visit) entered: one level up.
    pub(super) fn walk_leave(&mut self, reenters: bool) {
        if !self.walk_counts(reenters) || self.dead() {
            return;
        }
        let w = self.tls_call(visits_call(false), vec![]);
        let down = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, w, cint(DEPTH_ONE, Ty::U64)),
        );
        self.tls_call(visits_call(true), vec![down]);
    }

    /// [`walk_visit`](Self::walk_visit) at the start of an entry's check of the object
    /// `untagged` (`reenters`: its type can lead back to itself): past the budget the entry
    /// returns at once.
    pub(super) fn walk_visit_entry(&mut self, reenters: bool, untagged: Operand) {
        let out = self.new_block();
        let go = self.new_block();
        self.walk_visit(reenters, out);
        self.goto(go);
        self.switch_to(out);
        self.terminate(Terminator::Return(untagged));
        self.switch_to(go);
    }

    /// Does the walk being generated walk a list's own field in a loop (`walk_tail`): the plain
    /// walk of a program that counts?
    pub(super) fn walk_loops(&self) -> bool {
        !self.many_strict && !self.many_scoped && self.cx.boxing.cycle_walks.get()
    }

    /// The plain walk's check of the object `o` of class `ty` and of the chain through its own
    /// field `tail` (`Cx::walk_tail`), in a loop: each node's other fields, then the next node,
    /// counted as a visit at the same depth, until the chain ends or the walk gives up. So a list
    /// needs no stack per node (module docs).
    pub(super) fn many_check_chain(&mut self, o: Operand, ty: TyId, tail: u32) {
        let cur = self.copy_to_temp(o, Ty::Ptr);
        let (head, end) = (self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let op = self.operand_place(Operand::Copy(Place::local(cur)), Ty::Ptr);
        for (i, t) in self.cx.adt_field_tys(ty).into_iter().enumerate() {
            if i as u32 != tail {
                let fp = self.field_place(&op, ty, i as u32);
                self.many_check(fp, t);
            }
        }
        let next = Operand::Copy(self.field_place(&op, ty, tail));
        let next = self.copy_to_temp(next, Ty::Ptr);
        let more = self.non_null(Operand::Copy(Place::local(next)));
        self.when(more, end);
        // One more visit, at this depth: the next node is entered as the loop goes on.
        self.walk_visit(true, end);
        self.walk_leave(true);
        self.assign(
            Place::local(cur),
            Rvalue::Use(Operand::Copy(Place::local(next))),
        );
        self.goto(head);
        self.switch_to(end);
    }

    /// Check the object `tagged` with its entry `f`: a call, or in the scoped walk a hand-over to
    /// std's work list (module docs).
    fn walk_enter(&mut self, f: Operand, tagged: Operand) {
        if !self.many_scoped {
            self.call_entry(f, vec![tagged], vec![Ty::Ptr], Ty::Ptr);
            return;
        }
        let (f, o) = (self.as_usize(f), self.as_usize(tagged));
        hooks::many_push(
            self,
            Construct::Transfer,
            ty::USize::arg(f),
            ty::USize::arg(o),
        )
        .emit(self);
    }

    fn many_check_variants(&mut self, place: &Place, ty: TyId) {
        self.for_each_variant(place, ty, |lw, _, parts| {
            for (pp, pt) in parts {
                lw.many_check(pp, pt);
            }
        });
    }

    fn many_check_option(&mut self, place: &Place, ty: TyId, e: TyId) {
        if self.cx.ty(ty) == Ty::Ptr {
            return self.many_check(place.clone(), e);
        }
        let done = self.new_block();
        let some = self.option_is_some(place, ty);
        self.when(some, done);
        self.many_check(proj(place, Proj::Field(1)), e);
        self.goto(done);
        self.switch_to(done);
    }

    fn many_check_elems(&mut self, arr: &Place, e: TyId) {
        if !self.many_reaches(e) {
            return;
        }
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        self.count_loop(k, len, |lw, k| {
            let p = lw.elem_place(arr, k, e);
            lw.many_check(p, e);
        });
    }

    /// `{ code, env }`: a heap env is checked by its transfer entry (`build_env_transfer`).
    fn many_check_closure(&mut self, place: &Place) {
        let hdr = self.cx.closure_agg();
        let (env, _) = self.closure_env(place);
        let done = self.new_block();
        let nn = self.non_null(env.clone());
        self.when(nn, done);
        let ep = self.operand_place(env.clone(), Ty::Ptr);
        let header = proj(&ep, Proj::Deref(Ty::Agg(hdr)));
        let drop = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&header, Proj::Field(0)))),
        );
        let heap = self.non_null(drop);
        self.when(heap, done);
        let f = self.env_transfer_entry(env.clone());
        // A frame env that owns captures has a drop entry and no transfer entry.
        let has = self.non_null(f.clone());
        self.when(has, done);
        self.walk_first(env.clone(), done);
        let tagged = self.tagged(env);
        self.walk_enter(f, tagged);
        self.goto(done);
        self.switch_to(done);
    }

    /// `p` tagged: an entry called with it checks instead of transferring. The low bit for the
    /// plain walk, `STRICT_TAG` or `SCOPED_TAG` for the others.
    fn tagged(&mut self, p: Operand) -> Operand {
        let tag = match (self.many_strict, self.many_scoped) {
            (true, _) => STRICT_TAG,
            (_, true) => SCOPED_TAG,
            _ => 1,
        };
        self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p, cint(tag, Ty::I64)),
        )
    }

    /// Prologue of an entry taking a possibly tagged pointer `p` (module docs): when tagged,
    /// run `check` on the untagged pointer and return that; otherwise continue. `check` is run
    /// twice in a program with a function in `shared(...)`, for each walk.
    pub(super) fn check_if_tagged(&mut self, p: vir::Local, check: impl Fn(&mut Self, Operand)) {
        let bits = self.rvalue_temp(
            Ty::U64,
            Rvalue::Cast(Operand::Copy(Place::local(p)), Ty::U64),
        );
        let low = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, bits.clone(), cint(1, Ty::U64)),
        );
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, low, cint(0, Ty::U64)));
        let (plain, other, no) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, plain, other);
        self.switch_to(plain);
        self.run_check(p, 1, &check);
        // The other walks' tags leave the low bit clear, so the plain walk's entry tests no more
        // than a transfer's did.
        self.switch_to(other);
        let (strict, scoped) = (
            self.cx.boxing.shared_fns.get(),
            self.cx.boxing.cycle_walks.get(),
        );
        if !strict && !scoped {
            self.goto(no);
            self.switch_to(no);
            return;
        }
        let tags = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, bits, cint(STRICT_TAG | SCOPED_TAG, Ty::U64)),
        );
        let mut cases = vec![];
        let strict_bb = strict.then(|| self.new_block());
        let scoped_bb = scoped.then(|| self.new_block());
        if let Some(b) = strict_bb {
            cases.push((STRICT_TAG, b));
        }
        if let Some(b) = scoped_bb {
            cases.push((SCOPED_TAG, b));
        }
        self.terminate(Terminator::Switch {
            value: tags,
            cases,
            default: no,
        });
        if let Some(b) = strict_bb {
            self.switch_to(b);
            self.many_strict = true;
            self.run_check(p, STRICT_TAG, &check);
            self.many_strict = false;
        }
        if let Some(b) = scoped_bb {
            self.switch_to(b);
            self.many_scoped = true;
            self.run_check(p, SCOPED_TAG, &check);
            self.many_scoped = false;
        }
        self.switch_to(no);
    }

    /// `check` on `p` without its tag `tag`, and return that.
    fn run_check(&mut self, p: vir::Local, tag: i128, check: &impl Fn(&mut Self, Operand)) {
        let untagged = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(
                BinOp::PtrAdd,
                Operand::Copy(Place::local(p)),
                cint(-tag, Ty::I64),
            ),
        );
        check(self, untagged.clone());
        self.terminate(Terminator::Return(untagged));
    }

    /// One walk of the value at `p` (concrete type `ty`), which every thread can now reach;
    /// `strict` for a function in `shared(...)` (module docs).
    pub(in crate::lower) fn many_walk(&mut self, strict: bool, p: Place, ty: TyId) {
        if !self.cx.reaches_fn(ty) {
            return;
        }
        // The plain walk's budget needs the scoped walk's scope (module docs).
        let budget = !strict && self.has_xfer();
        if budget {
            self.cx.note_cycle_walk();
        }
        // Every walk leaves the count at 0 (a walk that panics may not: the next one may then take
        // the scoped walk sooner, which checks the same).
        let budget = budget && self.cx.boxing.cycle_walks.get();
        self.many_strict = strict;
        if strict {
            self.cx.note_shared_fn();
            self.xfer_begin();
        }
        self.many_check(p.clone(), ty);
        self.end_walk_scope();
        self.many_strict = false;
        if budget {
            // Gave up: the scoped walk from the root, and what it handed on.
            let n = self.tls_call(visits_call(false), vec![]);
            let done = self.new_block();
            let counted = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Ne, n.clone(), cint(0, Ty::U64)),
            );
            self.when(counted, done);
            self.tls_call(visits_call(true), vec![cint(0, Ty::U64)]);
            let over = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Ge, n, cint(GAVE_UP, Ty::U64)),
            );
            self.when(over, done);
            self.many_scoped = true;
            self.xfer_begin();
            self.many_check(p, ty);
            hooks::many_drain(self, Construct::Transfer).emit(self);
            self.xfer_end();
            self.many_scoped = false;
            self.goto(done);
            self.switch_to(done);
        }
    }

    /// Can the walk being generated find anything in a value of `t`?
    fn many_reaches(&mut self, t: TyId) -> bool {
        match self.many_strict {
            true => self.cx.reaches_held(t),
            false => self.cx.reaches_fn(t),
        }
    }

    /// Check the value at `p` (concrete type `ty`) with the walk being generated.
    pub(in crate::lower) fn many_check(&mut self, p: Place, ty: TyId) {
        if !self.many_reaches(ty) {
            return;
        }
        let a = self.addr(p);
        let glue = match (self.many_strict, self.many_scoped) {
            (true, _) => Glue::ManyCheckStrict,
            (_, true) => Glue::ManyCheckScoped,
            _ => Glue::ManyCheck,
        };
        let f = self.cx.func_direct(Work::Glue(glue, ty), self.mode);
        self.call(vir::Callee::Func(f), vec![a], None, false);
    }
}
