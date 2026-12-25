//! The arguments of a call that may give back a wrapper as the type of one (`throws::wrappers`): what
//! they are checked as has the wrapper's errors.
//!
//! A type argument known before the arguments (`def<F>(…)`) gets them first. One that the arguments
//! give has them only after: a literal function inside an argument's type (`() => () => null` for a
//! `() => T`) was checked without. A function's frame can hold a wrapper that converts it; where
//! there is none (a module's constant), the arguments are checked again.
//!
//! Such calls nested in each other's arguments would each check theirs twice, 2^n for n levels. So
//! the type arguments a call was checked again with are remembered for it: checked once more inside
//! an outer call's arguments, it starts with them.

use velt_common::Span;

use super::args::Callable;
use crate::body::recheck::Mark;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

/// A call checked before: its place, the type arguments known before its arguments and the type
/// expected of it.
pub(crate) type WrapperCall = (Span, Vec<Option<TyId>>, Option<TyId>);

impl FnCx<'_, '_> {
    /// The `count` arguments of a call of `c`, at `span` with `exp` expected of it, checked by `check`
    /// with the type arguments known so far (`slots`), which it adds to (module docs).
    pub(super) fn args_of_wrapper(
        &mut self,
        (c, count): (&Callable, usize),
        slots: &mut Vec<Option<TyId>>,
        (span, exp): (Span, Option<TyId>),
        check: impl Fn(&mut Self, &mut Vec<Option<TyId>>) -> Vec<hir::Expr>,
    ) -> Vec<hir::Expr> {
        self.wrapper_errors(c, slots, span);
        // An argument that is a `T` itself converts without a frame.
        let own = |s: &Self, t: TyId| matches!(s.cx.ty.kind(t), TyKind::Param(_));
        if !self.frameless()
            || (c.params.iter().take(count)).all(|p| own(self, p.ty))
            || !self.may_wrap(c)
        {
            return check(self, slots);
        }
        let call: WrapperCall = (span, slots.clone(), exp);
        if let Some(known) = self.wrapper_calls.get(&call) {
            *slots = known.clone();
            return check(self, slots);
        }
        let (first, frames) = (Mark::here(self.cx), self.trial_frames());
        let checked = check(self, slots);
        if !self.wrapper_errors(c, slots, span) {
            return checked;
        }
        first.rollback(self.cx);
        self.restore_trial_frames(frames);
        // The rollback drops the closures made, which no later check may name.
        let closure =
            |s: &Self, t: TyId| (s.cx.ty).any_in(t, &mut |_, k| matches!(k, TyKind::Closure(_)));
        if !slots.iter().flatten().any(|&t| closure(self, t)) {
            self.wrapper_calls.insert(call, slots.clone());
        }
        check(self, slots)
    }
}
