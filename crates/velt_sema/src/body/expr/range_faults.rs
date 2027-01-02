//! A call of a std method that raises Node's `RangeError` for an argument out of range
//! (`s.repeat(n)`, `x.toFixed(d)`, `d.toISOString()`; velt_common `std_hooks/range_faults.rs`,
//! #4186), in a `try` with a `catch` of the same function: a runtime fault, which adds nothing to
//! what the function throws. Its `catch` is typed as one that takes a `RangeError`, as a call
//! through `any`'s takes a `TypeError` (catch_any.rs), and the variant that throws is loaded for
//! lowering to call (velt_vir `fault_variants.rs`). A call anywhere else stops the program.

use velt_common::std_hooks::{literal_passes, range_fault, HOOKS};

use super::catch_any::AnyTry;
use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, TyId, TyKind};

#[path = "range_faults_overridden.rs"]
mod overridden;

/// The runtime faults a `try` body may raise, which its `catch` is typed for.
#[derive(Clone, Copy)]
pub(crate) struct Faults {
    pub(crate) calls_any: AnyTry,
    /// It calls through `any`, reads or writes a member of one, or makes a runtime fault: a typed
    /// `catch` widens for it (#4690).
    pub(crate) widens: bool,
    /// It calls `JSON.stringify`.
    pub(crate) json: bool,
    /// Something in it raises a `TypeError`.
    pub(crate) typed: bool,
    /// Something in it raises a `RangeError` (range_faults.rs).
    pub(crate) ranged: bool,
}

impl FnCx<'_, '_> {
    /// Counts the call `h` when it may raise a `RangeError` a `catch` here takes (module docs).
    pub(in crate::body) fn note_range_fault(&mut self, h: &hir::Expr) {
        if self.f.catch_depth == 0 || self.cx.scopes[self.module].is_std {
            return;
        }
        let H::Call {
            callee: Callee::Def(d, _),
            args,
        } = &h.kind
        else {
            return;
        };
        let Some(fault) = self.cx.try_fn(*d).and_then(|f| range_fault(&f.name)) else {
            return;
        };
        if literal_passes(fault, &args.iter().map(literal).collect::<Vec<_>>()) {
            return;
        }
        let variant = (HOOKS.iter())
            .position(|h| h.qualified() == fault.variant)
            .expect("ICE: a range fault's variant is a hook");
        if self.cx.hook_fn(&HOOKS[variant], h.span).is_some() {
            crate::body::lazy_std::ask_hook(self.cx, variant);
            // Those that throw a `TypeError` are of a call through `any`, counted as such.
            let typed = [
                velt_common::std_hook!(any_arg_or_throw),
                velt_common::std_hook!(any_empty_or_throw),
                velt_common::std_hook!(any_member_or_throw),
            ];
            if !typed.contains(&fault.variant) {
                self.f.range_faults += 1;
            }
        }
    }

    /// The types a `catch` may have for what the `try` raises, the exact ones first: both classes
    /// together, then the `TypeError` alone. For a `RangeError` also `Error` and `any`, for a body
    /// that asks what the exact type rules out: `e instanceof Refused` of a class of the program,
    /// `typeof e === "string"`, `e.code`.
    pub(super) fn fault_classes(&mut self, faults: Faults) -> Vec<TyId> {
        let class = |cx: &mut Self, on: bool, name: &str| on.then(|| cx.error_class(name));
        let te = class(self, faults.typed, "TypeError").flatten();
        let range = class(self, faults.ranged, "RangeError").flatten();
        let both = (te.is_some() && range.is_some()).then(|| self.cx.join_errors(te, range));
        let error = class(self, faults.ranged, "Error").flatten();
        let any = self.cx.any_type().filter(|_| faults.ranged);
        (both.flatten().into_iter())
            .chain(te)
            .chain(range.filter(|_| te.is_none()))
            .chain(error)
            .chain(any)
            .collect()
    }

    /// The prelude's error class `name`.
    fn error_class(&mut self, name: &str) -> Option<TyId> {
        let d = self.cx.prelude_adt(name)?;
        Some(self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }
}

/// The whole number of 0 or more argument `e` is written as, also as a `number` or a value of an
/// optional parameter.
pub(super) fn literal(e: &hir::Expr) -> Option<u128> {
    match &e.kind {
        H::Lit(hir::Lit::Int(v)) => Some(v.get()),
        H::Lit(hir::Lit::Float(v)) => {
            (*v >= 0.0 && v.fract() == 0.0 && *v < 1e9).then_some(*v as u128)
        }
        H::Cast(e) | H::WrapSome(e) => literal(e),
        _ => None,
    }
}
