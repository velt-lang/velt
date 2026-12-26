//! The set of the cycle collector's that a lock keeps (std/lang/hooks/cycles_callback.velt): the word
//! for it beside the lock's value, and which callbacks may put what they release there.
//!
//! An object in a lock's set is looked at by whichever task holds the lock next, so it has to be
//! one that only this lock leads to. A callback that can reach no other tracked object releases no
//! other: what it is given is the lock's value, module state is refused to it (velt_sema
//! `module_state.rs`: also to the functions, accessors and hooks it runs), what it takes along
//! was transferred, and what another lock's callback, a channel or a task gives it is a copy or
//! has no other reference. Left are its captures (`callback_reaches_tracked`) and what
//! `getStore()` gives, which says so when it runs (`cycleOpens`).

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};
use crate::lower::module_state::walk_block_all;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{Local, Operand, Place, Ty};

impl FnLower<'_, '_> {
    /// Std's `cycleLocked` for the lock whose set's word is at `word`; what `cycleUnlocked` takes
    /// back. `open`: the callback may reach tracked objects that are not behind the lock.
    pub(super) fn cycle_locked(&mut self, word: Place, open: bool) -> Local {
        let at = self.addr(word);
        let at = ty::USize::arg(self.as_usize(at));
        let open = ty::USize::arg(cint(i128::from(open), Ty::U64));
        let before = self.temp(Ty::U64);
        hooks::cycle_locked(self, Construct::Cycles, at, open).emit_to(self, Place::local(before));
        before
    }

    /// Has the lock `m` its address for good: behind `shared(...)`, or in an object of a class? Its
    /// set is found by it. One in a variable or an array may move (`return shared(m)`), and has none.
    pub(super) fn lock_stays(&mut self, m: &hir::Expr) -> bool {
        let mut at = m;
        loop {
            let t = self.sub(at.ty);
            if matches!(self.cx.kind(t), TyKind::Shared(_)) || self.cx.is_class(t) {
                return true;
            }
            match &at.kind {
                hir::ExprKind::Field { base, .. } => at = base,
                _ => return false,
            }
        }
    }

    /// The word for the set of the lock of type `lock` at `place`: after its value.
    pub(super) fn lock_set_word(&mut self, place: &Place, lock: TyId) -> Place {
        let at = self.lock_value_index(lock);
        self.field_place(place, lock, at + 1)
    }

    /// Before the value of the lock of type `lock` at `place` drops: std's `cycleLockGone`, which
    /// gives the lock's set up, where it may have one.
    pub(in crate::lower) fn lock_set_gone(&mut self, place: &Place, lock: TyId) {
        let vty = self.lock_value_ty(lock);
        if !self.lock_keeps_tracked(vty) {
            return;
        }
        let word = self.lock_set_word(place, lock);
        let done = self.new_block();
        let has = Operand::Copy(word.clone());
        let has = self.rvalue_temp(
            Ty::Bool,
            crate::vir::Rvalue::Binary(crate::vir::BinOp::Ne, has, cint(0, Ty::U64)),
        );
        self.when(has, done);
        let at = self.addr(word);
        let at = ty::USize::arg(self.as_usize(at));
        hooks::cycle_lock_gone(self, Construct::Cycles, at).emit(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// May the callback `f` of a lock get at an object of a tracked class by what it captured, but for
    /// the `inside` fields of its environment, which go into the lock? A function value that is no
    /// literal or function's name may.
    pub(super) fn callback_reaches_tracked(&mut self, f: &hir::Expr, inside: &[u32]) -> bool {
        let d = match &f.kind {
            hir::ExprKind::Closure(d) => *d,
            hir::ExprKind::FnRef(..) => return false,
            _ => return true,
        };
        let f = self.cx.fn_def(d);
        let header = self.cx.env_header(d);
        let captures: Vec<&hir::Capture> = (f.captures.iter().enumerate())
            .filter(|(k, _)| !inside.contains(&(header + *k as u32)))
            .map(|(_, c)| c)
            .collect();
        captures.into_iter().any(|c| {
            let t = self.sub(f.body.locals[c.inner.0 as usize].ty);
            self.cx.reaches_tracked(t)
                && !(is_borrowed(c) && self.reads_parts_only(&f.body, c.inner))
        })
    }

    /// Does `body` use its variable `v` only to get at fields that lead to no tracked object
    /// (`this.limit`, `config.name.length`)? Then it neither releases nor keeps one that `v` leads to.
    fn reads_parts_only(&mut self, body: &hir::Body, v: hir::LocalId) -> bool {
        let (mut uses, mut parts) = (0usize, Vec::new());
        let mut hidden = false;
        walk_block_all(&body.block, &mut |e| match &e.kind {
            hir::ExprKind::Local(l, _) if *l == v => uses += 1,
            hir::ExprKind::Field { base, .. } if matches!(base.kind, hir::ExprKind::Local(l, _) if l == v) =>
            {
                parts.push(e.clone());
            }
            hir::ExprKind::Closure(d) => {
                let inner = self.cx.fn_def(*d);
                hidden |= inner.captures.iter().any(|c| c.outer == v);
            }
            hir::ExprKind::AdtLit { spread, .. } => {
                hidden |= spread.iter().any(|s| s.sources.contains(&v));
            }
            _ => {}
        });
        !hidden
            && uses == parts.len()
            && parts.iter().all(|e| {
                let t = self.sub(e.ty);
                // A proxy's trap may get at anything.
                let trapped = match &e.kind {
                    hir::ExprKind::Field { base, index, .. } => {
                        let base = self.sub(base.ty);
                        self.cx.trapped_field(base, *index)
                    }
                    _ => true,
                };
                !trapped && !self.cx.reaches_tracked(t)
            })
    }
}

fn is_borrowed(c: &hir::Capture) -> bool {
    matches!(c.mode, hir::PassMode::Borrow | hir::PassMode::BorrowMut)
}

impl Cx<'_> {
    /// May a value of type `t` lead to an object the collector tracks? Through a
    /// function, an interface value, an `any` or a promise it may.
    fn reaches_tracked(&mut self, t: TyId) -> bool {
        let mut seen = FxHashSet::default();
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            if self.cycle_class(t) {
                return true;
            }
            match self.kind(t) {
                // Another lock's value, or a number or text: reached by no callback but its own.
                TyKind::Shared(_) => {}
                TyKind::Dyn(..)
                | TyKind::FnPtr { .. }
                | TyKind::Closure(_)
                | TyKind::Promise(..)
                | TyKind::Param(_)
                | TyKind::Op(..) => return true,
                TyKind::Array(e) => work.push(e),
                TyKind::Adt(_, args) => {
                    if self.is_generator_obj(t) {
                        return true;
                    }
                    // What a class of std's keeps elsewhere for its type arguments (a weak map).
                    work.extend(args);
                    match self.class_family_fields(t) {
                        Some(parts) => work.extend(parts),
                        None => return true,
                    }
                }
                _ => work.extend(self.part_types(t)),
            }
        }
        false
    }
}
