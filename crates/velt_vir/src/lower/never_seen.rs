//! An object whose functions take a type argument seen as one whose functions take `never` there
//! (velt_sema `iface_adapt_never.rs`: `Arms<string, R>` as an `Arms<never, R>`), an `Upcast`: the
//! same object, as no function can be called through the target.
//!
//! An `any` holding the object as the target (or one of its functions) could call them, with a
//! function type that says they take `never`. So where the program has such an `any`, the cast stops
//! with a `TypeError` instead ([`FnLower::never_held_stop`]). What the program's `any` values hold is
//! known once everything else is lowered, as for `Glue::AnyIface`; a type an `any` is only converted
//! to counts as held, as when the object with the method is in an `any` that could call it.

use velt_sema::hir::{AdtKind, Def, TyId, TyKind};

use super::glue::Glue;
use super::FnLower;
use crate::vir::{Callee, Const, Operand, Place, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Is the `Upcast` of a `from` to a `to` one of these: two object types of the same fields, but
    /// for functions that take `never` in `to`? Told by the fields: an instance of a generic type
    /// and an object type written with its fields are one type here, of either's definition.
    fn seen_at_never(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Adt(a, _), TyKind::Adt(b, _)) = (self.cx.kind(from), self.cx.kind(to)) else {
            return false;
        };
        let object = |d| matches!(self.cx.hir.def(d), Def::Adt(x) if x.kind != AdtKind::Class);
        if from == to || !object(a) || !object(b) {
            return false;
        }
        let names = |d| self.cx.adt_def(d).fields.iter().map(|f| &f.name);
        if !names(a).eq(names(b)) {
            return false;
        }
        let (xs, ys) = (self.cx.adt_field_tys(from), self.cx.adt_field_tys(to));
        let differ: Vec<(TyId, TyId)> = (xs.into_iter().zip(ys))
            .map(|(x, y)| (self.cx.canon(x), self.cx.canon(y)))
            .filter(|(x, y)| x != y)
            .collect();
        !differ.is_empty() && differ.into_iter().all(|(x, y)| self.as_taking_never(x, y))
    }

    /// Is `y` a function type (or an optional one) as `x` is, that takes `never` where they differ?
    fn as_taking_never(&self, x: TyId, y: TyId) -> bool {
        match (self.cx.kind(x), self.cx.kind(y)) {
            (TyKind::Option(x, _), TyKind::Option(y, _)) => self.as_taking_never(x, y),
            (TyKind::FnPtr { params: p, .. }, TyKind::FnPtr { params: q, .. }) => {
                p.len() == q.len()
                    && (p.iter().zip(&q)).all(|(a, b)| a == b || self.cx.is_never(*b))
            }
            _ => false,
        }
    }

    /// Is the `Upcast` of a `from` to a `to` one of these that is built as a new value from the
    /// same fields? As with a function with properties ([`FnLower::callable_copy`]), the two types
    /// are counted boxes once the program has been lowered with it, and then the value is the same
    /// box. (One layout: only a type that an `any` holds has room for more keys, and there the cast
    /// stops, [`Self::never_held_stop`].)
    pub(super) fn never_copy(&mut self, from: TyId, to: TyId) -> bool {
        if !self.seen_at_never(from, to) {
            return false;
        }
        for t in [from, to] {
            self.cx.note_share(t);
            self.cx.note_identity(t);
        }
        !(self.cx.boxed(from) && self.cx.boxed(to))
    }

    /// Stops at the `Upcast` of a `from` to a `to`, one of these, where an `any` may hold a `to`
    /// (module docs).
    pub(super) fn never_held_stop(&mut self, from: TyId, to: TyId) {
        if self.dead() || !self.seen_at_never(from, to) {
            return;
        }
        let f = self.cx.late_glue(Glue::NeverHeld, to);
        let held = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), vec![], Some(held.clone()), false);
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(held), bad, ok);
        self.switch_to(bad);
        let name = self.any_target_name(from);
        self.panic_msg(&format!(
            "TypeError: the {name} can't be given to a method made at `never` in a program where an `any` may hold one: not supported yet (#6287)"
        ));
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
    }

    /// The body of `Glue::NeverHeld` of `ty`.
    pub(super) fn never_held_body(&mut self, ty: TyId) {
        let mut held = self.cx.held_as_any(ty);
        for f in self.cx.adt_field_tys(ty) {
            let f = match self.cx.kind(f) {
                TyKind::Option(x, _) => x,
                _ => f,
            };
            let takes_never = match self.cx.kind(f) {
                TyKind::FnPtr { params, .. } => params.iter().any(|p| self.cx.is_never(*p)),
                _ => false,
            };
            held |= takes_never && self.cx.held_as_any(f);
        }
        let held = Operand::Const(Const::Bool(held), Ty::Bool);
        self.terminate(Terminator::Return(held));
    }
}
