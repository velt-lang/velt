//! Module constants that hold a function (`const f = (x) => x + 1`, `const g = declared`), read
//! without the module lock.
//!
//! Such a constant is evaluated once and kept in the module state, as Node evaluates it once
//! (hir_encodings.md "Module state"). Reaching a slot takes the process-wide module lock, which the
//! task then holds to the end of its poll (rt_abi.md), so tasks that read any such constant would run
//! one at a time. A function that captures nothing is the same value whenever it is made, a code
//! pointer and no environment: nothing in the slot can change and nothing is counted. So a read asks
//! only whether the slot is initialized ([`Access::Fixed`]), as a read before that is Node's
//! `ReferenceError`, and is then the function itself, which the backend may call directly.
//!
//! As before, through the slot:
//! - in a program without the executor, which has one thread and no lock: its code stays the same;
//! - where functions have an identity of their own (`Boxing::fn_identity`): the slot holds the one
//!   environment that carries it, whose count is not atomic;
//! - under `velt dev`, where a save may give the constant another function;
//! - a slot the program assigns.
//!
//! What the function itself reaches is its own matter: `() => n++` of a module `let` takes the lock
//! at `n`. A function's properties (`f.x = 1`) take it too (any_fn_props.rs).

use velt_sema::hir::{self, ExprKind as E};

use super::super::hook_calls::{self as hooks, ty, HookTy};
use super::Access;
use crate::lower::{cint, FnLower, Work};
use crate::vir::{self, Local, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The function constant `d`, in slot `slot` of the module state, always holds, read without the
    /// lock (module docs). `None`: it is read through its slot.
    pub(in crate::lower) fn fixed_slot(&mut self, d: hir::DefId, slot: u32) -> Option<Operand> {
        if self.cx.jit || !self.cx.executor_loaded() || self.cx.fn_identity() {
            return None;
        }
        let f = self.fixed_fn(d, 0)?;
        Some(self.made_in(slot, f))
    }

    /// Part `index` of the class value that constant `base` always holds (`new C()`, `C.name`), read
    /// without the lock (module docs).
    pub(in crate::lower) fn fixed_part(&mut self, base: &hir::Expr, index: u32) -> Option<Operand> {
        let E::Global(d) = base.kind else { return None };
        let slot = self.slot_of(d)?;
        if self.cx.jit || !self.cx.executor_loaded() || self.cx.fn_identity() {
            return None;
        }
        let part = self.fixed_class(d, 0)?.get(index as usize)?;
        Some(self.made_in(slot, part))
    }

    /// The value of `f`, which is the same whenever it is made, once `slot` is initialized.
    fn made_in(&mut self, slot: u32, f: &hir::Expr) -> Operand {
        self.cx.module_desc();
        self.cx.note_slot(slot);
        let access = self.cx.func(Work::ModuleAccess(Access::Fixed));
        let block = Place::local(self.temp(Ty::Ptr));
        let args = vec![cint(i128::from(self.cx.state_key(slot)), Ty::U64)];
        self.call(vir::Callee::Func(access), args, Some(block), false);
        let saved = std::mem::take(&mut self.targs);
        let v = self.expr(f);
        self.targs = saved;
        v
    }
}

impl<'h> FnLower<'_, 'h> {
    /// The expression of the function that constant `d` always holds, which captures nothing.
    fn fixed_fn(&mut self, d: hir::DefId, depth: u32) -> Option<&'h hir::Expr> {
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            return None;
        };
        // A constant of a constant of one: as deep as programs write them.
        if depth > 8 || g.weak || g.c_global.is_some() || self.slot_reassigned(d) {
            return None;
        }
        let init = unshared(&g.init);
        match &init.kind {
            E::Closure(c) => {
                let f = self.cx.fn_def(*c);
                let plain = f.captures.is_empty() && f.generics == 0;
                (plain && self.cx.marked_wrapper(*c).is_none()).then_some(init)
            }
            E::FnRef(f, targs) => {
                let (own, wanted) = self.fn_ref_errors(*f, targs, init.ty);
                (own == wanted).then_some(init)
            }
            E::Global(of) => self.fixed_fn(*of, depth + 1),
            _ => None,
        }
    }

    /// The parts of the class value that constant `d` always holds: an object no source can write into,
    /// of functions that capture nothing and the class's name (velt_sema `ctor_values.rs`).
    fn fixed_class(&mut self, d: hir::DefId, depth: u32) -> Option<&'h [hir::Expr]> {
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            return None;
        };
        if depth > 8 || g.weak || self.slot_reassigned(d) {
            return None;
        }
        match &unshared(&g.init).kind {
            E::Global(of) => self.fixed_class(*of, depth + 1),
            E::AdtLit {
                def,
                fields,
                spread: None,
                ..
            } => {
                let names = &self.cx.adt_def(*def).fields;
                let hidden = names.iter().all(|f| f.name.starts_with('#'));
                let fixed = hidden
                    && self.cx.adt_def(*def).kind != hir::AdtKind::Class
                    && fields.iter().all(|f| match &f.kind {
                        E::Closure(c) => {
                            let f = self.cx.fn_def(*c);
                            f.captures.is_empty() && f.generics == 0
                        }
                        E::Lit(hir::Lit::Str(_)) => true,
                        _ => false,
                    });
                fixed.then_some(&fields[..])
            }
            _ => None,
        }
    }

    /// The body of [`Access::Fixed`] in `self`, a bare function: its name, parameters and result.
    pub(in crate::lower) fn fixed_access_body(&mut self) -> (&'static str, Vec<Ty>, Ty) {
        let slot: Local = self.new_local(Ty::U64, Some("slot".into()));
        let slot = Operand::Copy(Place::local(slot));
        let block = match self.cx.module_sched() && !self.cx.isolates {
            true => {
                let desc = self.cx.module_desc();
                let d = self.desc_arg(desc);
                let b = hooks::sched_module_fixed(self, ty::USize::arg(d), ty::U64::arg(slot));
                let b = b.emit(self).op();
                self.rvalue_temp(Ty::Ptr, Rvalue::Cast(b, Ty::Ptr))
            }
            // One thread, or a worker's copy: no lock is taken, or it is as before.
            false => self.state_through(slot, false),
        };
        self.terminate(Terminator::Return(block));
        ("_Gmodule_fixed", vec![Ty::U64], Ty::Ptr)
    }
}

/// `e` without the shares around it: another reference to a value that has no count.
fn unshared(mut e: &hir::Expr) -> &hir::Expr {
    while let E::Call {
        callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
        args,
    } = &e.kind
    {
        let [inner] = &args[..] else { break };
        e = inner;
    }
    e
}
