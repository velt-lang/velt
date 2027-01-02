//! What a value held as `any` or `unknown` throws when called as a function type
//! (`dynamic_as_fn`, #4856): the closure calling it lets the errors leave it, and a type whose
//! written `throws` can't hold them refuses the conversion.

use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::fn_hiding::Unwrap;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

/// `FnCx::dyn_fn`: the closure being made calls a value held as `any` (`forwarding`: what that
/// call throws leaves it, whatever its type allows).
#[derive(Default)]
pub(crate) struct DynFnState {
    pub forwarding: bool,
    /// In a conversion function lowering calls (`dynamic_fn_views.rs`): the function types the
    /// program widens a value of. A closure made there as one of them gets a rest entry
    /// (`hidden_entry.rs` `dynamic_entry`). `None` in a body: they are not known yet.
    pub widened: Option<std::rc::Rc<crate::fn_hiding::Widened>>,
    /// The last closure made has one.
    pub entered: bool,
    /// The one made for the last closure of a body, which gets it if the program widens a value of
    /// its type (`crate::fn_hiding::settle_entries`).
    pub waiting: Option<DefId>,
    /// The next `forwarding` passes its first argument as `this` (`dynamic_fn_views/method.rs`).
    pub method: bool,
}

impl DynFnState {
    /// The rest entry of the last closure made, as the hide of its conversion has it.
    pub(super) fn take_entry(&mut self) -> Unwrap {
        let entered = std::mem::take(&mut self.entered);
        match self.waiting.take() {
            Some(entry) => Unwrap::Waiting(entry),
            None if entered => Unwrap::Cast,
            None => Unwrap::No,
        }
    }
}

impl FnCx<'_, '_> {
    /// An argument of type `arg`, held as `any` or `unknown`, for parameter type `pat`, a
    /// function type whose `throws` is a type parameter not inferred yet (`apply<E>(f: (x:
    /// string) => number throws E)`, std's `forEach<E>`): the function it holds throws what a
    /// call through `any` throws, so in a program where such calls throw
    /// ([`crate::ctx::Ctx::any_calls_now`]) the type parameter takes that error, not `never`,
    /// which would leave the errors of the wrapper it converts to nowhere to go.
    pub(super) fn any_arg_error_slot(&mut self, pat: TyId, arg: TyId, slots: &mut [Option<TyId>]) {
        if self.cx.dynamic(arg).is_none() {
            return;
        }
        let pat = self.cx.ty.core(pat).unwrap_or(pat);
        let TyKind::FnPtr { throws, .. } = *self.cx.ty.kind(pat) else {
            return;
        };
        let TyKind::Param(k) = *self.cx.ty.kind(throws) else {
            return;
        };
        if slots.get(k as usize).is_none_or(|s| s.is_some()) || !self.cx.any_calls_now() {
            return;
        }
        slots[k as usize] = self.cx.any_error();
    }

    /// A value held as `any` called as function type `exp`: what the function it holds throws
    /// is known only when it runs, and leaves the call (`any_calls`). A function type written
    /// without `throws` takes it (a site: its errors are inferred from what is stored into it).
    /// One the program writes with a `throws` that doesn't allow `any`, or returning a promise
    /// (its `throws` is its promise's, so its calls throw nothing), can't hold it: the conversion
    /// is an error, wherever it is (an assertion, an annotated variable, an argument). A type of
    /// the standard library (a callback's, whose error type an argument may infer) is not one.
    pub(super) fn report_dynamic_throws(&mut self, exp: TyId, span: Span) {
        let TyKind::FnPtr { throws, ret, .. } = *self.cx.ty.kind(exp) else {
            return;
        };
        let site = self.cx.ty.inferred_fns.contains(&exp) || self.cx.is_fn_site_type(exp);
        if site || !self.cx.written_throws_fns.contains(&exp) {
            return;
        }
        let promise = matches!(self.cx.ty.kind(ret), TyKind::Promise(..));
        // With one error type for all, a call of any function value may throw, one that returns a promise
        // too.
        let promise = promise && !crate::throws::common::common().types;
        if !promise && !self.allows_no_any(throws) {
            return;
        }
        let shown = match throws == self.cx.ty.never && !promise {
            true => format!("{} throws never", self.cx.display(exp)),
            false => self.cx.display(exp),
        };
        let allows = match (promise, throws == self.cx.ty.never) {
            (true, _) => "can't throw when called (its `throws` is what its promise rejects with)"
                .to_string(),
            (false, true) => "does not allow throwing".to_string(),
            (false, false) => format!("allows only `{}`", self.cx.display(throws)),
        };
        self.cx.error(
            Diagnostic::error(
                format!("cannot convert a value held as `any` or `unknown` to `{shown}`: the function it holds may throw anything, and `{shown}` {allows}"),
                span,
            )
            .with_note("call the function from an arrow of that type instead (`(k) => f(k) as R`), whose errors are checked, or write the function type without `throws`: its errors are then inferred from what is stored into it"),
        );
    }
}

/// The closure `e` makes (through the blocks holding its captures), if it makes one.
pub(super) fn closure_def(e: &hir::Expr) -> Option<DefId> {
    match &e.kind {
        H::Closure(d) => Some(*d),
        H::Block(b) => b.value.as_deref().and_then(closure_def),
        _ => None,
    }
}
