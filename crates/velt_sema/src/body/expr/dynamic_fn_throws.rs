//! What a value held as `any` or `unknown` throws when called as a function type
//! (`dynamic_as_fn`, #4856): the closure calling it lets the errors leave it, and a type whose
//! written `throws` can't hold them refuses the conversion.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::consume::Synth;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

/// `FnCx::dyn_fn`: the closure being made calls a value held as `any` (`forwarding`: what that
/// call throws leaves it, whatever its type allows).
#[derive(Default)]
pub(crate) struct DynFnState {
    pub forwarding: bool,
    /// The closure being made throws on what its call raises itself, too: the `TypeError` of an
    /// argument or a result that doesn't convert ([`FnCx::rethrowing`]).
    pub rethrows: bool,
    /// In a conversion function lowering calls (`dynamic_fn_views.rs`): the function types the
    /// program widens a value of. A closure made there as one of them gets a rest entry
    /// (`hidden_entry.rs` `dynamic_entry`).
    pub widened: std::rc::Rc<crate::fn_hiding::Widened>,
    /// The last closure made has one.
    pub entered: bool,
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
        slots[k as usize] = self.cx.any_type();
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

impl FnCx<'_, '_> {
    /// A value held as `any` is converted to function type `exp` here: does the closure calling it
    /// throw on what its call raises ([`Self::rethrowing`])?
    pub(super) fn note_made_fn(&mut self, exp: TyId) -> bool {
        if self.cx.scopes[self.module].is_std {
            return false;
        }
        // Not `any_calls_now`, for which the program would be checked again wherever a function
        // held throws: only one that calls it in a `try` is.
        let throws = self.cx.any_calls_flagged() || self.cx.fn_sites.any_now.live;
        let made = &mut self.cx.fn_sites.any_now.made_fns;
        if !throws && !made.contains(&exp) {
            made.push(exp);
        }
        self.dyn_fn.rethrows = throws;
        throws
    }

    /// A function value of type `t` is called here: in a `try` with a `catch`, that takes the
    /// `TypeError` of an argument or a result that doesn't convert ([`Ctx::fault_caught`]).
    pub(super) fn note_caught_call(&mut self, t: TyId) {
        let caught = &mut self.cx.fn_sites.any_now.caught_fns;
        if self.f.catch_depth > 0 && !caught.contains(&t) {
            caught.push(t);
        }
    }

    /// `{ try { return <call>; } catch (e) { throw e; } }`, the body of the closure calling a value
    /// held as `any`: a fault is thrown to a `catch` of its own function only (velt_vir
    /// any_not_fn.rs), which is the closure here, so that `catch` sends it on to the caller's
    /// as an error the held function throws.
    pub(super) fn rethrowing(&self, call: ast::Expr) -> ast::Block {
        let syn = Synth::new(call.span, self.f.locals.len());
        syn.block(vec![syn.stmt(ast::StmtKind::Try {
            body: syn.block(vec![syn.stmt(ast::StmtKind::Return(Some(call)))]),
            catch: Some((
                Some(syn.ident_pat("<fault>")),
                syn.block(vec![syn.stmt(ast::StmtKind::Throw(syn.name("<fault>")))]),
            )),
            finally: None,
        })])
    }
}

impl Ctx<'_> {
    /// Does the program call a function value in a `try` with a `catch` whose type is one it
    /// converted a value held as `any` to? The call may raise a `TypeError` then, as a call through
    /// `any` that throws does (`throws::any_calls`), whatever the functions held throw.
    pub(crate) fn fault_caught(&self) -> bool {
        let now = &self.fn_sites.any_now;
        // As written: the types of two sites differ in what they throw.
        let shape = |t: TyId| match self.ty.kind(t) {
            TyKind::FnPtr { params, ret, .. } => Some((params, ret)),
            _ => None,
        };
        (now.caught_fns.iter()).any(|&c| {
            let c = shape(c);
            c.is_some() && now.made_fns.iter().any(|&m| shape(m) == c)
        })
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
