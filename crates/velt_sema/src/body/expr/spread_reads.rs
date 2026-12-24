//! How often the source of an array spread may be read (`spread_array.rs`, #5520): one that is a
//! place is read again, for its length and where it is pushed, unless its read runs something; and
//! one that may be an array of the program's is copied before an element after it runs.

use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::visit_ref;

impl FnCx<'_, '_> {
    /// Has reading the place `e` to be done once: is there a call (a getter, `next()` in an
    /// index), an `await` or an assignment in it, or a read of an object that may be a proxy,
    /// whose trap runs? Not the conversion of a number to an index (`xs[i + 1]`) or a `Math`
    /// function of numbers, which give the same again.
    pub(super) fn read_runs(&mut self, e: &hir::Expr) -> bool {
        let proxies = self.program_makes_proxies();
        let math = self.cx.prelude_adt("Math");
        let mut runs = false;
        visit_ref::exprs_in(e, &mut |e| {
            runs |= match &e.kind {
                H::Call { callee, args } => match callee {
                    Callee::Intrinsic(Intrinsic::ArrayLen | Intrinsic::StrLen) => false,
                    c if self.is_math_f32(c) => false,
                    Callee::Def(d, _) => {
                        let f = self.cx.fn_info(*d);
                        let index = f.name.ends_with("hooks/number::floatIndex");
                        // `Math.random()` takes none.
                        let of_numbers = math.is_some_and(|m| f.owner == Some(m))
                            && !args.is_empty()
                            && args.iter().all(|a| self.cx.ty.is_numeric(a.ty));
                        !(index || of_numbers)
                    }
                    _ => true,
                },
                H::Await(_) | H::New { .. } | H::Assign { .. } | H::CompoundAssign { .. } => true,
                H::Field { base, .. } => proxies && self.may_be_proxy(base.ty),
                _ => false,
            }
        });
        runs
    }

    /// May a value of type `t` be a typed proxy: is it a class's of the program or an object's?
    fn may_be_proxy(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _)
            if self.cx.enum_info(*d).is_none() && !crate::any_iface_sites::std_def(self.cx, *d))
    }
}

/// Is `h` an array nothing of the program's holds: a literal, or a copy the compiler makes?
pub(super) fn is_new_array(h: &hir::Expr) -> bool {
    crate::fresh_returns::fresh_callees(h).is_some_and(|f| f.is_empty())
}
