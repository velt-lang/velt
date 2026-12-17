//! A read or a write through a value of type `never`: a field or an element of it, or a method
//! called on it (of a type parameter's bound, an interface or a class: `k[0]` where `k` narrowed
//! to `never`, `x.a`, `x.a = 1` or `x.get()` in a body of `f<never>`). Such a value has no
//! layout to read from or write to. Only a value the types rule out reaches this code (one from
//! `any`, which a conversion to `T | null` at `T = never` takes as TypeScript's erased one does).
//! The base is evaluated for its effects, the program stops with a `TypeError`, and the
//! position after it is dead, as a read of a `never` local does (`local_expr`).

use super::FnLower;
use crate::vir::{Operand, Terminator};
use velt_sema::hir::{self, Callee, ExprKind as E};

impl FnLower<'_, '_> {
    /// `e` read through a value of type `never` (module docs): its value, a placeholder at a
    /// dead position; `None` for any other expression.
    pub(super) fn never_receiver(&mut self, e: &hir::Expr) -> Option<Operand> {
        // The base, then what is evaluated before the access fails, in order (an element's
        // index; the value of an assignment, which JavaScript evaluates before the write).
        let (base, before) = match &e.kind {
            E::Field { base, .. } => (&**base, vec![]),
            E::Index { base, index, .. } => (&**base, vec![&**index]),
            E::Call {
                callee: Callee::ParamMethod { .. } | Callee::Virtual { .. },
                args,
            } => (args.first()?, vec![]),
            // A method of a class bound (`x.get()` for `T extends Base`): its receiver. A plain
            // function given a `never` (`assertNever(x)`) is called as it is.
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if matches!(self.cx.hir.def(*d), hir::Def::Fn(f) if f.self_ty.is_some()) => {
                (args.first()?, vec![])
            }
            E::Assign { place, value } => match &place.kind {
                E::Field { base, .. } => (&**base, vec![&**value]),
                E::Index { base, index, .. } => (&**base, vec![&**index, &**value]),
                _ => return None,
            },
            // A compound assignment reads the place first.
            E::CompoundAssign { place, .. } => match &place.kind {
                E::Field { base, .. } => (&**base, vec![]),
                E::Index { base, index, .. } => (&**base, vec![&**index]),
                _ => return None,
            },
            _ => return None,
        };
        // A receiver converted to its bound (`x` of a `T extends Base` as the `Base` its method
        // takes): the value converted.
        let mut base = base;
        while let E::Upcast(x) | E::ToDyn { expr: x, .. } = &base.kind {
            base = x;
        }
        let t = self.sub(base.ty);
        if !self.cx.is_never(t) {
            return None;
        }
        self.expr_stmt(base);
        for x in before {
            self.expr_stmt(x);
        }
        if self.dead() {
            return Some(super::unit());
        }
        self.panic_msg("TypeError: a value of type `never` was read");
        self.terminate(Terminator::Unreachable);
        let dead = self.new_block();
        self.switch_to(dead);
        let et = self.sub(e.ty);
        let vt = self.cx.ty(et);
        Some(self.zero_value(vt))
    }
}
