//! What a value held as `any` or `unknown` throws when called as a function type
//! (`dynamic_as_fn`, #4856): the closure calling it lets the errors leave it, and a type whose
//! written `throws` can't hold them refuses the conversion.

use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

/// `FnCx::dyn_fn`: the closure being made calls a value held as `any` (`forwarding`: what that
/// call throws leaves it, whatever its type allows), and the type of the type assertion
/// (`e as T`) being checked (`asserted_to`), which the program wrote.
#[derive(Default)]
pub(crate) struct DynFnState {
    pub forwarding: bool,
    pub asserted_to: Option<TyId>,
}

impl FnCx<'_, '_> {
    /// A value held as `any` called as function type `exp`: what the function it holds throws
    /// is known only when it runs, and leaves the call (`any_calls`). A `throws` written in
    /// `exp` that doesn't allow `any` can't hold it, so the conversion is an error; one written
    /// without `throws` takes it (its errors are inferred from what is stored into it).
    pub(super) fn report_dynamic_throws(&mut self, exp: TyId, span: Span) {
        let TyKind::FnPtr { throws, ret, .. } = *self.cx.ty.kind(exp) else {
            return;
        };
        // A function returning a promise rejects with its errors there.
        if matches!(self.cx.ty.kind(ret), TyKind::Promise(..)) {
            return;
        }
        let user = !self.cx.scopes[self.module].is_std;
        // Written without `throws`: a site, whose set takes what is stored into it (`fn_types`).
        let site = self.cx.ty.inferred_fns.contains(&exp) || self.cx.is_fn_site_type(exp);
        // Only a type written in a type assertion (`x as unknown as F`): a parameter's type may
        // have an error type inferred from the argument (`xs.forEach(f)`).
        let asserted = self.dyn_fn.asserted_to == Some(exp);
        if !user || site || !asserted || !self.allows_no_any(throws) {
            return;
        }
        let (shown, errs) = (self.cx.display(exp), self.cx.display(throws));
        let allows = match throws == self.cx.ty.never {
            true => "does not allow throwing".to_string(),
            false => format!("allows only `{errs}`"),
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
