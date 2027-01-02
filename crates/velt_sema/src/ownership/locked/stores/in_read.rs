//! What only a store in an `RwLock`'s `read` callback is asked: which objects the callback counts as its own.

use super::super::regions::OUT;
use super::super::summary::outer_mode;
use super::{is_copy, unshared, Stores};
use crate::body::places::place_root;
use crate::hir::{Expr, ExprKind as E, LocalId, UseMode};

impl Stores<'_, '_, '_, '_> {
    /// For a `read` callback, where variables of its bodies go into the caller's containers, and
    /// where what may be the caller's objects go into variables of its bodies
    /// (`super::stored_then_given`).
    pub(super) fn note_order(
        &mut self,
        root: Option<LocalId>,
        value: &Expr,
        (dest, bits): (u8, u8),
        whole: bool,
    ) {
        if self.r.read.is_none() {
            return;
        }
        let x = unshared(value);
        if let (true, E::Local(l, _)) = (whole && dest & OUT != 0, &x.kind) {
            let l = *l;
            if !self.r.is_home(self.def, l) {
                for (d, l) in self.r.same_object(self.def, l) {
                    self.r.outed.push((d, l, value.span));
                }
            }
        }
        let Some(root) = root.filter(|&r| !self.r.is_home(self.def, r)) else {
            return;
        };
        let counted = self.cx.is_shared_value(value.ty) && !self.cx.is_string_value(value.ty);
        if bits & OUT != 0 && counted && !is_copy(self.cx, x) {
            for (d, l) in self.r.same_object(self.def, root) {
                self.r.inbound.push((d, l, value.span));
            }
        }
    }

    /// Does a change through `recv` (a call changing it) reach an element of an object the
    /// `read` callback made that may hold the caller's objects (`h.rows[0].push(5)`)? At run
    /// time the callback cannot tell such an element from the value's own.
    pub(super) fn writes_caller_part(&mut self, recv: &Expr) -> bool {
        if self.r.read.is_none() || outer_mode(recv) != Some(UseMode::BorrowMut) {
            return false;
        }
        let mut x = recv;
        let mut indexed = false;
        loop {
            match &x.kind {
                E::Index { base, .. } => {
                    indexed = true;
                    x = base;
                }
                E::Field { base, .. } | E::UnwrapSome(base, _) => x = base,
                _ => break,
            }
        }
        let E::Local(l, _) = x.kind else {
            return false;
        };
        indexed && self.r.made_locals.contains(&(self.def, l)) && self.r.get(self.def, l) & OUT != 0
    }

    /// Does a closure made in a `read` callback change, through `recv`, a variable of the
    /// callback bound to a call's result (`const g = first(mine)`)? It may name the caller's
    /// object or the callback's own, which a closure cannot tell apart.
    pub(super) fn changes_call_alias(&mut self, recv: &Expr) -> bool {
        if self.r.read.is_none() || self.def == self.r.callback {
            return false;
        }
        let Some(root) = place_root(recv) else {
            return false;
        };
        let k = self.r.key((self.def, root));
        k.0 == self.r.callback
            && self.r.call_locals.contains(&k)
            && outer_mode(recv) == Some(UseMode::BorrowMut)
    }
}
