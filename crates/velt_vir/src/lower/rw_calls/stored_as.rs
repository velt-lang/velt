//! An object that a `read` callback makes and stores into the caller's containers as an interface
//! value (`found.push(box)`, `found` a `Holder[]`; #8656). It stays the same object there, as one stored
//! by its class does. The check follows an object that is stored by its class and refuses to put an
//! object of the caller's into it after that, which the reader would hold uncounted in what is the
//! caller's by then. It doesn't follow one converted on the way. So where the reader goes on using such an
//! object, and the object may be given one the lock counts, readers take turns (as_caller.rs).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, Callee, ExprKind as K, Intrinsic, LocalId, TyId, TyKind};

use crate::lower::{takes_out, FnLower};

impl FnLower<'_, '_> {
    /// Is `x`, which the caller's containers get as an interface value, an object the reader may
    /// share with them? Notes that readers take turns where that needs it (module docs).
    pub(in crate::lower) fn stored_as_interface(&mut self, x: &hir::Expr) -> bool {
        let t = self.sub(x.ty);
        // Anything else goes into a box of the interface value's own.
        if !self.cx.is_class(t) {
            return false;
        }
        // One of the caller's own counts as the caller's wherever it is changed.
        let own = !self.captured_root(takes_out::strip(x));
        if own && !self.given_away(x) && self.given_later(t, &mut FxHashSet::default()) {
            self.cx.facts.reads_mixed.set();
        }
        true
    }

    /// Is `x` an object that nothing of the reader's refers to any more: made right here, or in a
    /// variable that only it was ever in, and which is moved out here?
    fn given_away(&mut self, x: &hir::Expr) -> bool {
        match &x.kind {
            K::New { .. } => true,
            K::Upcast(x) => self.given_away(x),
            K::Local(l, hir::UseMode::Move) => self.only_in(*l),
            _ => false,
        }
    }

    fn only_in(&mut self, l: LocalId) -> bool {
        let (given, in_closure) = self.values_given(l);
        let made = |e: &hir::Expr| matches!(takes_out::strip(e).kind, K::New { .. });
        if in_closure || !given.iter().all(|&(e, part)| !part && made(e)) {
            return false;
        }
        let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) else {
            return false;
        };
        let mut shared = false;
        crate::lower::module_state::walk_block_all(&f.body.block, &mut |e| {
            shared |= match &e.kind {
                K::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share),
                    args,
                } => args.iter().any(|a| is_local(a, l)),
                // Given to a function or a method, which may keep it.
                K::Call { args, .. } => args.iter().any(|a| is_local(a, l)),
                _ => false,
            }
        });
        !shared
    }

    /// May an object of class `t` be given an object the lock counts once it is made?
    fn given_later(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if !seen.insert(t) {
            return false;
        }
        let parts = self.cx.part_types(t);
        (parts.into_iter().enumerate()).any(|(i, p)| {
            if !self.cx.reaches_lock_set(p) && !self.cx.is_dynamic(p) {
                return false;
            }
            if self.cx.field_given_late(t, i as u32) {
                return true;
            }
            let p = match self.cx.kind(p) {
                TyKind::Option(e, _) => e,
                _ => p,
            };
            match self.cx.is_class(p) {
                true => !self.cx.lock_counted(p) && self.given_later(p, seen),
                // A list, a map or a function's variables.
                false => true,
            }
        }) || matches!(self.cx.kind(t), TyKind::Adt(d, _) if self.cx.has_subclasses(d))
    }
}

fn is_local(e: &hir::Expr, l: LocalId) -> bool {
    matches!(takes_out::strip(e).kind, K::Local(x, _) if x == l)
}
