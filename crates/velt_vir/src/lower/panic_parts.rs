//! A panic's message in parts, on WebAssembly (std/lang/hooks/panic_parts.velt): its texts, its
//! numbers and the place it was raised at are given to std one after the other, which writes them.
//! Joined where the panic is raised, as natively, they bring std's string building and number
//! printing into every module with a checked index, and most of a small one is that. The process
//! ends after the message, so nobody can tell. Not in a program that catches panics, whose catch
//! takes the message as one string.

use velt_sema::hir::{self, TyKind};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::template::{flatten, Part};
use super::{c_call, ice, FnLower};
use crate::vir::{Const, Operand, Place, Terminator, Ty, STR_AGG};

/// The panic of an index outside a typed array.
const INDEX_OUT_OF_BOUNDS: &str = concat!(
    velt_common::std_module!(lang_typed_array),
    "/out_of_bounds::indexOutOfBounds"
);

/// A part of a message whose value is known.
pub(super) enum Said {
    /// A string's address.
    Text(Operand),
    /// A `u64`, and whether it is an `i64`'s bits.
    Whole(Operand, bool),
}

impl FnLower<'_, '_> {
    /// Does a panic of this program give std its message in parts?
    pub(super) fn panics_in_parts(&self) -> bool {
        let raise = velt_common::std_hooks::hook_index::panic_raise;
        c_call::wasm32(&self.cx.target)
            && !self.cx.demands(raise)
            && self
                .cx
                .std_hook_callable(velt_common::std_hook!(panic_starts))
    }

    fn flushes(&self) -> Operand {
        Operand::Const(Const::Bool(!self.in_writer()), Ty::Bool)
    }

    /// The panic of the message `msg` and the place `at` (strings' addresses).
    pub(super) fn panic_call_at(&mut self, msg: Operand, at: Operand) {
        if self.dead() {
            return;
        }
        let flush = ty::Bool::arg(self.flushes());
        let call = hooks::panic_exit_at(self, ty::Str::arg(msg), ty::Str::arg(at), flush);
        call.emit(self);
        self.terminate(Terminator::Unreachable);
    }

    /// The panic of the message `parts` and the place `at`.
    pub(super) fn panic_call_parts(&mut self, parts: Vec<Said>, at: Operand) {
        self.panic_starts();
        for p in parts {
            self.panic_says(p);
        }
        self.panic_ends(at);
    }

    fn panic_starts(&mut self) {
        let flush = ty::Bool::arg(self.flushes());
        hooks::panic_starts(self, flush).emit(self);
    }

    fn panic_says(&mut self, part: Said) {
        let call = match part {
            Said::Text(a) => hooks::panic_text(self, ty::Str::arg(a)),
            Said::Whole(n, signed) => {
                let signed = ty::Bool::arg(Operand::Const(Const::Bool(signed), Ty::Bool));
                hooks::panic_whole(self, ty::U64::arg(n), signed)
            }
        };
        call.emit(self);
    }

    fn panic_ends(&mut self, at: Operand) {
        hooks::panic_ends(self, ty::Str::arg(at)).emit(self);
        self.terminate(Terminator::Unreachable);
    }

    /// `panic(msg)` where `msg` is a template of texts and numbers: whether it was lowered here.
    pub(super) fn panic_template(&mut self, msg: &hir::Expr) -> bool {
        let joined = matches!(
            &msg.kind,
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::StrConcat),
                ..
            }
        );
        if !joined || self.names_place() || !self.panics_in_parts() {
            return false;
        }
        let mut parts = vec![];
        flatten(msg, &mut parts, &mut |c| self.const_cond(c));
        if !self.evaluable_first(&parts) {
            return false;
        }
        let values = self.eval_parts(&parts);
        if self.dead() {
            return true;
        }
        let of_index = self.cx.cur_def.is_some_and(|d| match self.cx.hir.def(d) {
            hir::Def::Fn(f) => f.name == INDEX_OUT_OF_BOUNDS,
            _ => false,
        });
        self.panic_starts();
        for (p, v) in parts.iter().zip(values) {
            let (e, v) = match (p, v) {
                (Part::Text(s), _) => {
                    let v = self.str_lit(s);
                    let a = self.operand_addr(v, Ty::Agg(STR_AGG));
                    self.panic_says(Said::Text(a));
                    continue;
                }
                (Part::Str(_), Some(v)) => {
                    let a = self.operand_addr(v, Ty::Agg(STR_AGG));
                    self.panic_says(Said::Text(a));
                    continue;
                }
                (Part::Format(e, _), Some(v)) => (e, v),
                _ => ice("a part of a message without a value"),
            };
            let t = self.sub(e.ty);
            let from = self.cx.ty(t);
            match self.cx.kind(t).clone() {
                TyKind::Int(it) => {
                    let wide = if it.is_signed() { Ty::I64 } else { Ty::U64 };
                    let v = self.cast_to(v, from, wide);
                    let v = self.cast_to(v, wide, Ty::U64);
                    self.panic_says(Said::Whole(v, it.is_signed()));
                }
                TyKind::Float(_) => {
                    let v = ty::F64::arg(self.cast_to(v, from, Ty::F64));
                    let call = match of_index {
                        true => hooks::panic_index(self, v),
                        false => hooks::panic_float(self, v),
                    };
                    call.emit(self);
                }
                _ => {
                    let text = self.bool_text(v);
                    self.panic_says(Said::Text(text));
                }
            }
        }
        let at = self.panic_at();
        self.panic_ends(at);
        true
    }

    /// `true` or `false` as a string's address.
    fn bool_text(&mut self, v: Operand) -> Operand {
        let p = self.temp(Ty::Ptr);
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(v, yes, no);
        for (bb, text) in [(yes, "true"), (no, "false")] {
            self.switch_to(bb);
            let lit = self.str_lit(text);
            let a = self.operand_addr(lit, Ty::Agg(STR_AGG));
            self.assign(Place::local(p), crate::vir::Rvalue::Use(a));
            self.goto(done);
        }
        self.switch_to(done);
        Operand::Copy(Place::local(p))
    }
}
