//! What a value held as `any` or `unknown` throws when called as a function type
//! (`dynamic_as_fn`, #4856): the closure calling it lets the errors leave it, and a type whose
//! written `throws` can't hold them refuses the conversion.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

/// `FnCx::dyn_fn`: the closure being made calls a value held as `any` (`forwarding`: what that
/// call throws leaves it, whatever its type allows).
#[derive(Default)]
pub(crate) struct DynFnState {
    pub forwarding: bool,
}

impl FnCx<'_, '_> {
    /// An argument held as `any` or `unknown` for parameter type `pat`, a function type whose
    /// `throws` is a type parameter not yet inferred (`apply<E>(f: (x: string) => number throws
    /// E)`, std's `forEach` callback): the function it holds throws what a call through `any`
    /// throws, so in a program where such calls throw ([`crate::ctx::Ctx::any_calls_now`]) the
    /// parameter takes that error, not `never`, which would leave the wrapper's errors nowhere
    /// to go.
    pub(super) fn any_arg_error_slot(
        &mut self,
        arg: &ast::Expr,
        pat: TyId,
        known: &mut [Option<TyId>],
        slots: &mut [Option<TyId>],
    ) {
        let pat = self.cx.ty.core(pat).unwrap_or(pat);
        let TyKind::FnPtr { throws, .. } = *self.cx.ty.kind(pat) else {
            return;
        };
        let TyKind::Param(k) = *self.cx.ty.kind(throws) else {
            return;
        };
        let k = k as usize;
        if known.get(k).is_none_or(|s| s.is_some()) {
            return;
        }
        // A value read from a name or a member (`held`, `o.f`), looked at as a trial: a function
        // written there is typed by the parameter, and other forms are left as they are.
        if !read_of_place(arg) {
            return;
        }
        let held = self
            .trial_type(arg)
            .is_some_and(|t| self.cx.dynamic(t).is_some());
        if !held || !self.cx.any_calls_now() {
            return;
        }
        let Some(any) = self.cx.any_type() else {
            return;
        };
        known[k] = Some(any);
        if let Some(s) = slots.get_mut(k) {
            *s = Some(any);
        }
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

/// Is `e` a read of a name or a member (`held`, `o.f`, `(o.f)`)?
fn read_of_place(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) => true,
        ast::ExprKind::Paren(x) => read_of_place(x),
        ast::ExprKind::Member { object, .. } => read_of_place(object),
        _ => false,
    }
}
