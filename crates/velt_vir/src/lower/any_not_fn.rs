//! Calling an `any` that holds no function (`f()` with `f` `undefined`, `o.missing()`): Node
//! throws a `TypeError` (`f is not a function`), which the program can catch (#1422). Lowering
//! throws the error, as `throw new TypeError(…)` does, where it is typed to go:
//!
//! - to the innermost `catch` of the same function when that `catch` takes a `TypeError`
//!   already (its type is `Error`, `TypeError`, a union with one, or `unknown` / `any`, from
//!   what the rest of the `try` body throws; the call adds nothing to what its `try` throws);
//! - out of the function when no `catch` of it encloses the call: sema counts the `TypeError`
//!   among what the function throws there (`expr::catch_any`), so an async function's promise
//!   rejects with it and a sync function's caller can catch it, as in Node; a function whose
//!   error type is written or fixed by its context without one keeps stopping;
//! - from a `finally` block, as from the code around its `try` (also out of the function);
//!   not on an early exit edge (`return`, `break`, a throw), where the `try`s it leaves are
//!   still in place.
//!
//! Anywhere else (a `catch` that does not take it, glue, the standard library) it stops the
//! process with the same message.

use velt_common::Span;
use velt_sema::hir::{self, TyId, TyKind};

use super::any_member::ST_CLASS_CALL;
use super::rt::Rt;
use super::{cint, ice, unit, FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Callee, Local, Operand, Place, Rvalue, Terminator, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// `TypeError: <text> is not a function`, thrown or stopping (module docs). Ends the block.
    pub(super) fn not_fn_error(&mut self, text: &str) {
        let msg = format!("{text} is not a function");
        if !self.throw_type_error(&msg) {
            self.panic_msg(&format!("TypeError: {msg}"));
            self.terminate(Terminator::Unreachable);
        }
    }

    /// Does a `TypeError` here reach a `catch` of this function (module docs)?
    pub(super) fn routes_type_error(&mut self) -> bool {
        self.type_error_routed().is_some()
    }

    /// `throw new TypeError(msg)` to the `catch` that takes it (module docs), ending the block;
    /// `false`, with nothing emitted, where none does.
    pub(super) fn throw_type_error(&mut self, msg: &str) -> bool {
        let Some((d, te, out)) = self.type_error_routed() else {
            return false;
        };
        if out && !self.runs_finally() {
            self.goto_not_fn_exit(msg, d, te);
            return true;
        }
        let str_ty = self.cx.intern(TyKind::Str);
        let span = Span::DUMMY;
        let lit = hir::Expr {
            kind: hir::ExprKind::Lit(hir::Lit::Str(msg.to_string())),
            ty: str_ty,
            span,
        };
        let new = hir::Expr {
            kind: hir::ExprKind::New {
                def: d,
                type_args: vec![],
                args: vec![lit],
            },
            ty: te,
            span,
        };
        self.throw(&new);
        true
    }

    /// Does a `finally` block run on the way out of the function from here?
    fn runs_finally(&self) -> bool {
        (self.scopes.iter().enumerate())
            .any(|(i, s)| matches!(s.kind, ScopeKind::Finally(Some(_))) && !self.left_by_edge(i))
    }

    /// The error leaves the function from here, with no `finally` on the way: this call's own
    /// cleanup, then the function's one exit for it ([`NotFnExit`]), which builds the error.
    fn goto_not_fn_exit(&mut self, msg: &str, d: hir::DefId, te: TyId) {
        let str_ty = self.cx.intern(TyKind::Str);
        let exit = match self.not_fn_exit {
            Some(x) => x,
            None => {
                let vt = self.vty(str_ty);
                let msg = self.new_local(vt, Some("not_fn.msg".into()));
                let loc = (self.cx.locs.is_some())
                    .then(|| self.new_local(Ty::Ptr, Some("not_fn.loc".into())));
                let x = NotFnExit {
                    block: self.new_block(),
                    msg,
                    loc,
                    class: d,
                    ty: te,
                };
                self.not_fn_exit = Some(x);
                x
            }
        };
        let text = self.str_lit(msg);
        self.assign(Place::local(exit.msg), Rvalue::Use(text));
        if let Some(loc) = exit.loc {
            let at = self.throw_loc_here();
            self.assign(Place::local(loc), Rvalue::Use(at));
        }
        self.emit_drops_from(0);
        if !self.dead() {
            self.goto(exit.block);
        }
    }

    /// After the body: the exit [`goto_not_fn_exit`](Self::goto_not_fn_exit) jumps to, when a
    /// call did. It builds `new TypeError(msg)`, records where the call was, and returns the
    /// error, as [`route_error`](Self::route_error) does out of the function.
    pub(super) fn finish_not_fn_exit(&mut self) {
        let Some(x) = self.not_fn_exit.take() else {
            return;
        };
        self.switch_to(x.block);
        self.push_scope(ScopeKind::Block);
        let obj = self.alloc_object_raw(x.ty);
        let ctor = self.cx.adt_def(x.class).ctor;
        if let Some(ctor) = ctor {
            let cargs = self.cx.ctor_type_args(ctor, x.ty);
            let str_ty = self.cx.intern(TyKind::Str);
            let vt = self.vty(str_ty);
            let text = self.copy_to_temp(Operand::Copy(Place::local(x.msg)), vt);
            let text = self.addr(Place::local(text));
            self.call_def(ctor, cargs, vec![Operand::Copy(obj.clone()), text], &[]);
        }
        self.new_inits(&obj, x.ty, ctor);
        if let Some(loc) = x.loc {
            self.call_rt(
                Rt::SetThrowLoc,
                vec![Operand::Copy(Place::local(loc))],
                None,
            );
        }
        let to = self
            .throws
            .unwrap_or_else(|| ice("not_fn exit without an error type"));
        let err = self.widen_error(Operand::Copy(obj), x.ty, to);
        self.write_err(err);
        let depth = self.scopes.len() - 1;
        self.emit_drops_from(depth);
        if self.asyncx.is_some() {
            self.finish_poll_err();
        } else {
            self.exit_return(unit());
        }
        self.pop_scope();
    }

    /// The prelude's `TypeError` class and type, when the innermost `catch` of this function
    /// can hold one as it is typed, and whether the error leaves the function. A module state
    /// initializer's scope, or none, stops the search: the error would leave the function,
    /// which it never does (module docs). So does a `catch` that takes nothing: an outer one
    /// would skip its body.
    fn type_error_routed(&mut self) -> Option<(hir::DefId, TyId, bool)> {
        if self.dead() || !self.user_body {
            return None;
        }
        // A `finally` block is lowered on each edge out of its `try`, with the scopes the edge
        // leaves still in place: they don't enclose its code (`left_by_edge`). With no `catch`
        // around it the error leaves the function, on every edge (an async body rejects).
        let scopes = self.scopes.iter().enumerate().rev();
        let mut inside = scopes.filter(|(i, _)| !self.left_by_edge(*i));
        let found = inside.find_map(|(_, s)| match &s.kind {
            ScopeKind::Try { ty, .. } => Some(Some(*ty)),
            ScopeKind::Uncaught | ScopeKind::CatchesNothing => Some(None),
            _ => None,
        });
        let (to, out) = match found {
            Some(to) => (to?, false),
            None => (self.throws?, true),
        };
        let (d, te) = self.type_error_def()?;
        self.takes_error(to, te).then_some((d, te, out))
    }

    /// The prelude's `TypeError` class and its type (looked up once per program).
    pub(super) fn type_error_def(&mut self) -> Option<(hir::DefId, TyId)> {
        let hir = self.cx.hir;
        let found = *self.cx.prelude_type_error.get_or_insert_with(|| {
            let name = velt_common::std_item!(prelude_error, "TypeError");
            (hir.defs.iter())
                .position(|d| matches!(d, hir::Def::Adt(a) if a.name == name))
                .map(|i| hir::DefId(i as u32))
        });
        let d = found?;
        Some((d, self.cx.intern(TyKind::Adt(d, vec![]))))
    }

    /// Can an error of type `to` hold one of class `from` ([`widen_error`](Self::widen_error)'s
    /// conversions)?
    pub(super) fn takes_error(&mut self, to: TyId, from: TyId) -> bool {
        if to == from || self.cx.is_dynamic(to) {
            return true;
        }
        if let TyKind::Option(payload, _) = self.cx.kind(to) {
            return self.takes_error(payload, from);
        }
        if self.cx.is_union(to) {
            return self.member_variant(to, from).is_some() || self.dynamic_member(to).is_some();
        }
        self.cx.is_class(to) && self.cx.bases_of(from).contains(&to)
    }

    /// After a call through `any` whose status is `st`: `ST_CLASS_CALL` (a class object called
    /// without `new`, `pc(1)`; any_glue.rs) leaves Node's message in the `any` at `out` (of type
    /// `any_ty`). Its `TypeError` (std's `classCallError`) is thrown where a `catch` of this
    /// function or its own error takes one, as `not_fn_error`'s; anywhere else the process stops with the message.
    pub(super) fn class_call_check(&mut self, st: &Operand, out: Place, any_ty: TyId) {
        if self.dead() {
            return;
        }
        let is = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_CLASS_CALL, Ty::U8)),
        );
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let hook = self
            .cx
            .std_hook_if_loaded(velt_common::std_hook!(class_call_error));
        match (self.type_error_routed(), hook) {
            (Some((_, te, _)), Some(h)) => {
                let fid = self.cx.func_for(h, vec![]);
                let unit = self.cx.intern(TyKind::Unit);
                let oa = self.addr(out.clone());
                self.finish_call(Callee::Func(fid), vec![oa], unit, Some(te));
                self.drop_glue(out, any_ty);
                self.terminate(Terminator::Unreachable);
            }
            _ => {
                let str_ty = self.cx.intern(TyKind::Str);
                let msg = self.any_unbox(&out, any_ty, str_ty);
                let m = Place::local(self.copy_to_temp(msg, Ty::Agg(STR_AGG)));
                let ma = self.addr(m);
                self.panic_with_key("", &ma, "");
                self.terminate(Terminator::Unreachable);
            }
        }
        self.switch_to(no);
    }
}

/// The one exit of a function for the `TypeError`s that leave it from calls through `any`
/// (`goto_not_fn_exit`): each call stores its message and location in `msg` and `loc` (with
/// source locations only), runs its own cleanup and jumps to `block`, which builds the error of
/// class `class` (type `ty`) once for all of them.
#[derive(Clone, Copy)]
pub(super) struct NotFnExit {
    block: BlockId,
    msg: Local,
    loc: Option<Local>,
    class: hir::DefId,
    ty: TyId,
}
