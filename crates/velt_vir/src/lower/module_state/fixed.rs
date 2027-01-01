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
//! A constant whose type has no count, or counts that are atomic (a number, a boolean, a text, a
//! `shared<T>`, `null` and unions of those), is read through its slot, but without the lock as well
//! ([`FnLower::fixed_by_type`]): the slot never changes, the block stays until the process ends, and
//! what is taken out of it is counted atomically. What a `shared<Mutex<T>>` holds is behind its own
//! lock. With the leak counters on the block goes at the end, so there the lookup takes the lock.
//!
//! As before, through the slot and with the lock:
//! - in a program without the executor, which has one thread and no lock: its code stays the same;
//! - under `velt dev`, where a save may give the constant another function;
//! - a slot the program assigns.
//!
//! Where the program compares functions or gives them properties (`Boxing::fn_identity`), a closure
//! has an environment of its own to tell it from the next one its code makes. One that captures
//! nothing and is made by an initializer of the module state, itself and not in a function or a call,
//! is the only one its code ever makes ([`Cx::is_once_made`]): its code tells it from any other
//! function, as a declared function's does, whose value has no environment either. So it has
//! nothing that is counted there too.
//!
//! A function written there and held as `any` (`const f: any = (n) => n + 1`) is read the same way: the
//! `any` is made at the read, of the one function.
//!
//! What the function itself reaches is its own matter: `() => n++` of a module `let` takes the lock
//! at `n`. A function's properties (`f.x = 1`) take it too (any_fn_props.rs).

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, ExprKind as E, TyKind};

use super::super::hook_calls::{self as hooks, ty, HookTy};
use super::Access;
use crate::lower::boxing::ShareKind;
use crate::lower::whole::Whole;
use crate::lower::{cint, record, Cx, FnLower, Work};
use crate::vir::{self, Local, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The function constant `d`, in slot `slot` of the module state, always holds, read without the
    /// lock (module docs). `None`: it is read through its slot.
    pub(in crate::lower) fn fixed_slot(&mut self, d: hir::DefId, slot: u32) -> Option<Operand> {
        if self.cx.jit || !self.cx.executor_loaded() {
            return None;
        }
        let f = self.fixed_fn(d, 0)?;
        Some(self.made_in(slot, f))
    }

    /// Is slot `slot` never assigned and of a type whose values several threads may read and take
    /// references to at once (module docs)?
    pub(super) fn fixed_by_type(&mut self, slot: u32) -> bool {
        if self.cx.jit || !self.cx.executor_loaded() {
            return false;
        }
        let state = self.cx.hir.module_state();
        let Some(d) = state.and_then(|m| m.slots.get(slot as usize).copied()) else {
            return false;
        };
        let hir::Def::Global(g) = self.cx.hir.def(d) else {
            return false;
        };
        !g.weak && self.cx.counts_atomically(g.ty, 0) && !self.slot_reassigned(d)
    }

    /// Part `index` of the class value that constant `base` always holds (`new C()`, `C.name`), read
    /// without the lock (module docs).
    pub(in crate::lower) fn fixed_part(&mut self, base: &hir::Expr, index: u32) -> Option<Operand> {
        let E::Global(d) = base.kind else { return None };
        let slot = self.slot_of(d)?;
        if self.cx.jit || !self.cx.executor_loaded() {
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
        let args = vec![cint(slot.into(), Ty::U64)];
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
                let once = self.cx.is_once_made(*c);
                (once && self.cx.marked_wrapper(*c).is_none()).then_some(init)
            }
            E::FnRef(f, targs) => {
                let (own, wanted) = self.fn_ref_errors(*f, targs, init.ty);
                (own == wanted).then_some(init)
            }
            E::Global(of) => self.fixed_fn(*of, depth + 1),
            // Held as `any`: the same function in it each time, whatever holds the `any` itself.
            E::ToDyn { expr, .. } => match &unshared(expr).kind {
                E::Closure(c) => {
                    let once = self.cx.is_once_made(*c);
                    (once && self.cx.marked_wrapper(*c).is_none()).then_some(init)
                }
                _ => None,
            },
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
            init => class_parts(self.cx.hir, init),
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

impl Cx<'_> {
    /// Has a value of type `t` no count, or only atomic ones?
    pub(super) fn counts_atomically(&mut self, t: hir::TyId, depth: u32) -> bool {
        if let Some(parts) = self.value_parts(t) {
            return depth < 4 && (parts.into_iter()).all(|p| self.counts_atomically(p, depth + 1));
        }
        // An object whose own count is atomic (atomic_class.rs); what it holds is asked in turn.
        if self.is_class(t) && self.atomic_class(t) {
            // One that holds its own kind is asked once.
            if self.atomic_walk.contains(&t) {
                return true;
            }
            self.atomic_walk.push(t);
            let parts = self.held_parts(t);
            let all = (parts.into_iter()).all(|p| self.counts_atomically(p, depth));
            self.atomic_walk.pop();
            return all;
        }
        match *self.raw_kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Literal(_)
            | TyKind::Shared(_) => true,
            TyKind::Option(x, _) => self.counts_atomically(x, depth),
            TyKind::Adt(d, ref args) if args.is_empty() && depth < 4 => match self.hir.def(d) {
                hir::Def::Enum(e) => (e.variants.iter())
                    .flat_map(|v| &v.payload)
                    .all(|p| self.counts_atomically(*p, depth + 1)),
                _ => false,
            },
            _ => false,
        }
    }

    /// The types of the fields of `t`, an object type whose values lie where they are held (`{ name:
    /// string }`): no field of one is ever assigned, or its values would be counted objects.
    pub(super) fn value_parts(&mut self, t: hir::TyId) -> Option<Vec<hir::TyId>> {
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return None;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return None;
        };
        // A struct may be changed where it lies.
        if a.is_copy || a.kind != hir::AdtKind::Anon && a.kind != hir::AdtKind::Struct {
            return None;
        }
        if !matches!(self.share_kind(t), ShareKind::Value | ShareKind::Plain) {
            return None;
        }
        let parts = self.fields_of(t).to_vec();
        let plain = (0..parts.len() as u32)
            .all(|i| self.cell_field(t, i).is_none() && self.weak_field(t, i).is_none());
        plain.then_some(parts)
    }

    /// Is closure `d`, which captures nothing, made once by an initializer of the module state (module
    /// docs)? Not under `velt dev`, where a save evaluates an initializer again.
    pub(in crate::lower) fn is_once_made(&mut self, d: hir::DefId) -> bool {
        if self.jit {
            return false;
        }
        let hir = self.hir;
        (self.once_made)
            .get_or_insert_with(|| record::table(|_| once_made(hir)))
            .contains(&d)
    }
}

/// The closures [`Cx::is_once_made`] says yes to: the initializers themselves, and the parts of the
/// class values.
fn once_made(hir: Whole<'_>) -> FxHashSet<hir::DefId> {
    let mut out = FxHashSet::default();
    let mut add = |e: &hir::Expr| {
        if let E::Closure(c) = &e.kind {
            if matches!(hir.def(*c), hir::Def::Fn(f) if f.captures.is_empty() && f.generics == 0) {
                out.insert(*c);
            }
        }
    };
    for &slot in hir.module_state().iter().flat_map(|m| &m.slots) {
        let hir::Def::Global(g) = hir.def(slot) else {
            continue;
        };
        let init = unshared(&g.init);
        add(init);
        if let E::ToDyn { expr, .. } = &init.kind {
            add(unshared(expr));
        }
        class_parts(hir, &init.kind)
            .unwrap_or_default()
            .iter()
            .for_each(&mut add);
    }
    out
}

/// The parts of the class value `init` makes: all hidden, functions without captures and its name.
fn class_parts<'h>(hir: Whole<'h>, init: &'h E) -> Option<&'h [hir::Expr]> {
    let E::AdtLit {
        def,
        fields,
        spread: None,
        ..
    } = init
    else {
        return None;
    };
    let hir::Def::Adt(adt) = hir.def(*def) else {
        return None;
    };
    let hidden = adt.fields.iter().all(|f| f.name.starts_with('#'));
    let class_value = hidden && adt.kind != hir::AdtKind::Class;
    let plain = |f: &hir::Expr| match &f.kind {
        E::Closure(c) => {
            matches!(hir.def(*c), hir::Def::Fn(f) if f.captures.is_empty() && f.generics == 0)
        }
        E::Lit(hir::Lit::Str(_)) => true,
        _ => false,
    };
    (class_value && fields.iter().all(plain)).then_some(&fields[..])
}

/// `e` without the shares around it: another reference to a value that has no count.
pub(super) fn unshared(mut e: &hir::Expr) -> &hir::Expr {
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
