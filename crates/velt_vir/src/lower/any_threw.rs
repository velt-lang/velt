//! Errors of functions called through `any` (#1938; hir_encodings.md "Member reads and calls").
//! In a program whose calls through `any` throw (`Program::any_calls_throw`: it converts a
//! throwing function to `any`, velt_sema `throws/any_calls.rs`), the `AnyApply` slot and the
//! field and method branches of the `AnyCall` slot call a throwing function with its error
//! caught: put into `*out` (as it is, in a program with one error type for all), the slot returns [`ST_THREW`]. At a call through `any`
//! in a user function (or one of the standard library modules that call through `any` on their
//! caller's behalf, `ANY_CALL_MODULES`), sema counted an `any` thrown, and the status sends the
//! error to the innermost `catch` or out of the function, as `throw` does; at any other caller
//! (glue, the rest of the standard library, a typed proxy's call) it ends the process with
//! Node's `Uncaught …` report,
//! as before. In another program the slots run such a function in an `Uncaught` scope, so its
//! error ends the process from there (`finish_ready_call`).

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::any_member::{ST_NOT_FN, ST_OK, ST_THREW};
use super::any_ready::Ready;
use super::any_reflect::THREW;
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The start of the names of the functions that read a value's entries to write JSON text, which
/// keep what threw for `JSON.stringify` to throw (std/encoding/json/any.velt).
const JSON_WRITERS: &str = "std/encoding/json/any::";

impl FnLower<'_, '_> {
    /// In a slot: the error type of a function it calls that throws `throws`, when the slot
    /// carries that error back (module docs).
    pub(super) fn slot_catches(&mut self, throws: Option<TyId>) -> Option<TyId> {
        let throws = throws?;
        self.cx.any_calls_throw().then_some(throws)
    }

    /// [`slot_catches`](Self::slot_catches) of a getter the read slot runs, whose error goes to
    /// who reads only with one error type for all: elsewhere velt_sema counts no read as throwing.
    pub(super) fn getter_catches(&mut self, throws: Option<TyId>) -> Option<TyId> {
        self.cx.hir.types().one_error?;
        self.slot_catches(throws)
    }

    /// [`any_invoke`](Self::any_invoke) in a slot of what may run an accessor
    /// ([`getter_catches`](Self::getter_catches)): what `r` throws goes to the `any` at `err`, with
    /// the status [`ST_THREW`].
    pub(super) fn any_invoke_handing(
        &mut self,
        r: &Ready,
        this: Operand,
        args: Vec<(Place, TyId)>,
        out: &Place,
        err: &Place,
    ) {
        match self.getter_catches(r.throws) {
            Some(e) => {
                let v = self.call_catching(e, err, vec![], |s| s.invoke_ready(r, this, args));
                self.any_box_result(v, r, out);
            }
            None => self.any_invoke(r, this, args, out),
        }
    }

    /// In a slot writing its result to the `any` at `out`: `call` (a call that throws `throws`)
    /// with its error caught, boxed into `*out`, and the slot returning [`ST_THREW`]. The owned
    /// values in `borrowed` (what the call borrows) are dropped after it on both ways out. The
    /// call's result, owned.
    pub(super) fn call_catching(
        &mut self,
        throws: TyId,
        out: &Place,
        borrowed: Vec<(Place, TyId)>,
        call: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let threw = super::cint(ST_THREW, Ty::U8);
        self.call_catching_by(throws, out, (threw, true), borrowed, call)
    }

    /// [`call_catching`](Self::call_catching) in a glue function that returns `threw` for a
    /// call that threw.
    pub(super) fn call_catching_as(
        &mut self,
        throws: TyId,
        out: &Place,
        threw: Operand,
        borrowed: Vec<(Place, TyId)>,
        call: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        self.call_catching_by(throws, out, (threw, false), borrowed, call)
    }

    /// The one error type of a program that has one: after [`ST_THREW`] the data word of the `any` at a
    /// slot's `out` is the error itself then, its descriptor that of `undefined`.
    fn kept_error(&mut self) -> Option<TyId> {
        let one = self.cx.hir.types().one_error?;
        (self.cx.ty(one) == Ty::Ptr).then_some(one)
    }

    /// [`Self::call_catching_as`]; `kept`: the error is put into `out` as [`Self::kept_error`] says.
    fn call_catching_by(
        &mut self,
        throws: TyId,
        out: &Place,
        (threw, kept): (Operand, bool),
        borrowed: Vec<(Place, TyId)>,
        call: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let vt = self.cx.ty(throws);
        let caught = self.new_local(vt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: throws,
        });
        self.push_scope(ScopeKind::Block);
        for (p, t) in borrowed {
            self.own_place(p, t);
        }
        let outer = std::mem::replace(&mut self.slot_catch, true);
        let v = call(self);
        self.slot_catch = outer;
        if let Operand::Copy(p) = &v {
            self.take_temp(&p.clone());
        }
        self.pop_scope();
        self.scopes.pop();
        let next = self.new_block();
        self.goto(next);
        self.switch_to(handler);
        let err = Operand::Copy(Place::local(caught));
        match self.kept_error().filter(|_| kept) {
            // (As it is: boxed, every class of error would have an `any` table, with all it names.)
            Some(one) => {
                let err = self.widen_error(err, throws, one);
                self.any_nothing_into(Nothing::Undefined, out);
                self.assign(proj(out, Proj::Field(0)), Rvalue::Use(err));
            }
            None => {
                let any = self.cx.any_ty();
                self.any_into(err, throws, any, out);
            }
        }
        self.terminate(Terminator::Return(threw));
        self.switch_to(next);
        v
    }

    /// After a read slot's status `st`: with one error type for all, what an accessor threw (in the
    /// `any` `out` points at) goes on from here. The status, for the other answers.
    pub(super) fn any_read_threw(&mut self, st: Operand, out: &Operand) -> Operand {
        if self.cx.hir.types().one_error.is_none() || !self.cx.any_calls_throw() {
            return st;
        }
        let st = Operand::Copy(Place::local(self.copy_to_temp(st, Ty::U8)));
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let read = proj(&self.operand_place(out.clone(), Ty::Ptr), Proj::Deref(avt));
        self.any_threw_check(&st, &read, true);
        st
    }

    /// After the call slot's status `st` was found not `ST_OK`: for [`ST_THREW`] (only in a
    /// program whose calls through `any` throw), the error in the `any` at `out` thrown where
    /// sema counted it (`routed`: a call through `any`, in a body that routes them), or reported as
    /// uncaught. Continues in the block for another status.
    pub(super) fn any_threw_check(&mut self, st: &Operand, out: &Place, routed: bool) {
        if !self.cx.any_calls_throw() || self.dead() {
            return;
        }
        let threw = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st.clone(), super::cint(ST_THREW, Ty::U8)),
        );
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(threw, yes, no);
        self.switch_to(yes);
        let any = self.cx.any_ty();
        let (err, from) = match self.kept_error() {
            Some(e) => (Operand::Copy(proj(out, Proj::Field(0))), e),
            None => (Operand::Copy(out.clone()), any),
        };
        let vt = self.cx.ty(from);
        let err = Operand::Copy(Place::local(self.copy_to_temp(err, vt)));
        match routed && self.routes_any_error() {
            true => self.route_error(err, from),
            false => self.uncaught_error(err, from),
        }
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(no);
    }

    /// After a call slot's status `st` was found not `ST_OK`: for `ST_REFUSED` (an argument that is
    /// no value of its parameter's type, any_errors.rs `refusing_args`) the `TypeError` whose
    /// message the `any` at `out` holds, to the `catch` of this function that takes it, or
    /// reported as uncaught. Continues in the block for another status.
    fn any_args_refused_check(&mut self, st: &Operand, out: &Place) {
        // A frozen array refuses a call that writes it too (any_frozen_array.rs).
        let frozen = !self.cx.boxing.frozen_arrays.is_empty();
        if !(self.cx.hir.refusals_caught() || frozen) || self.dead() {
            return;
        }
        let refused = super::cint(super::any_set::ST_REFUSED, Ty::U8);
        let is = Rvalue::Binary(BinOp::Eq, st.clone(), refused);
        let is = self.rvalue_temp(Ty::Bool, is);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        // In std's code it goes where what the function called throws goes (`any_call_routes`).
        let routes = self.cast_routes;
        self.cast_routes |= self.any_call_routes && self.cx.hir.types().one_error.is_some();
        self.write_refused(out);
        self.cast_routes = routes;
        self.switch_to(no);
    }

    /// After a slot call: a `TypeError` for a status other than `ST_OK`. `not_fn`: the callee's
    /// text for `ST_NOT_FN`, and whether the error is thrown where a `catch` of this function
    /// takes it (a call through `any` in user code, any_not_fn.rs) rather than a panic.
    /// `threw`: a call slot's `*out`, and whether a function's error it holds (`ST_THREW`) is
    /// thrown here or reported as uncaught (any_threw.rs).
    pub(super) fn any_status_check(
        &mut self,
        st: Operand,
        unsupported: (&str, Option<&Operand>, &str),
        not_fn: Option<(&str, bool)>,
        threw: Option<(&Place, bool)>,
    ) {
        let ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st.clone(), super::cint(ST_OK, Ty::U8)),
        );
        let (good, bad) = (self.new_block(), self.new_block());
        self.branch(ok, good, bad);
        self.switch_to(bad);
        if let Some((out, routed)) = threw {
            self.any_threw_check(&st, out, routed);
            self.any_args_refused_check(&st, out);
        }
        if let Some((text, thrown)) = not_fn {
            self.uses_this_check(&st, Some(text), thrown);
            let nf = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, st.clone(), super::cint(ST_NOT_FN, Ty::U8)),
            );
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(nf, yes, no);
            self.switch_to(yes);
            match thrown {
                true => self.not_fn_error(text),
                false => {
                    self.uncaught_type_error(&format!("{text} is not a function"));
                }
            }
            self.switch_to(no);
        }
        let (before, key, after) = unsupported;
        if let Some(k) = key {
            self.fn_changed_check(&st, k);
        }
        match key {
            Some(k) => {
                self.throw_refused_key(before, k, after);
                if !self.dead() {
                    self.panic_with_key(before, k, after);
                }
            }
            None => {
                let before = before.trim_start_matches("TypeError: ");
                self.refuse_any(&format!("{before}{after}"));
            }
        }
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(good);
    }

    /// Does an `any` thrown here reach a `catch` that takes it, or leave a function that throws
    /// (what sema counted for a call through `any`; `route_error` converts it to the function's
    /// error type or reports it)? `route_error`'s search.
    fn routes_any_error(&mut self) -> bool {
        if !self.any_call_routes {
            return false;
        }
        let any = self.cx.any_ty();
        let scopes = self.scopes.iter().enumerate().rev();
        let mut open = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        let to = open.find_map(|(_, s)| match s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(ty)),
            ScopeKind::Uncaught => Some(None),
            _ => None,
        });
        match to {
            Some(Some(ty)) => self.takes_error(ty, any),
            Some(None) => false,
            // Out of a function that throws: `route_error` converts it to the function's error
            // type, or reports it as uncaught (`any_error_into`).
            None => self.may_leave(Some(any)).is_some(),
        }
    }

    /// The type `jsonThrew` (std/lang/hooks/json_fault.velt) takes: `Error`.
    fn json_error_ty(&mut self) -> TyId {
        let Some(d) = self.cx.prelude_error() else {
            super::ice(format_args!("a writer of JSON text without `Error`"));
        };
        self.cx.intern(TyKind::Adt(d, vec![]))
    }

    /// After a value was read (`OP_VALUE`, `OP_HOOK`; `st` its answer): the error in the `any` at
    /// `value` when the program's code it ran threw. A writer of JSON text keeps it for
    /// `JSON.stringify` to throw (std/lang/hooks/json_fault.velt), the value being `undefined`;
    /// anywhere else it ends the program, reported as uncaught.
    pub(super) fn reflect_threw(&mut self, st: Place, value: &Place) {
        if self.dead() {
            return;
        }
        let threw = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(st), cint(THREW, Ty::U64)),
        );
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(threw, yes, no);
        self.switch_to(yes);
        let any = self.cx.any_ty();
        let json = matches!(self.cx.cur_def.map(|d| self.cx.hir.def(d)),
            Some(hir::Def::Fn(f)) if f.name.starts_with(JSON_WRITERS));
        let hook = self
            .cx
            .std_hook_if_loaded(velt_common::std_hook!(json_threw));
        match hook.filter(|_| json) {
            Some(h) => {
                let error = self.json_error_ty();
                let e = self.any_error_into(Operand::Copy(value.clone()), error);
                if !self.dead() {
                    self.call_plain(h, vec![], vec![e], None);
                    self.any_nothing_into(Nothing::Undefined, value);
                    self.goto(no);
                }
            }
            None => {
                self.uncaught_error(Operand::Copy(value.clone()), any);
                if !self.dead() {
                    self.terminate(Terminator::Unreachable);
                }
            }
        }
        self.switch_to(no);
    }
}
