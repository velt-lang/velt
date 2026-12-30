//! Function values passed to a standard timer (`setTimeout`, `setInterval`, `setImmediate`),
//! which takes the promise to run (`() => Promise<void>`) where JavaScript takes any function
//! and drops what it gives.
//!
//! An arrow without parameters whose result nothing needs is checked as an `async` one
//! (`FnCx::is_void_task`), and a function with a name is called by a wrapper that is
//! (`FnCx::callback_adapter`). Any other value (`setTimeout((): number => save(), 0)`, `this.close`,
//! `this.tick.bind(this)`, `later(5)`, one held as `any`) is read once, where it is passed, and
//! wrapped the same way ([`FnCx::task_value`]): `async () => f()`, which waits for the promise
//! `f` may give.

use velt_common::std_hooks::{hook_index, HOOKS};
use velt_syntax::ast;

use super::args::as_arrow;
use super::callback::{Callee, Wrap};
use super::callback_wrap::{Arg, Plan, Shape};
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

/// Is `t` written `void`?
pub(super) fn is_void(t: &ast::TypeExpr) -> bool {
    matches!(t.kind, ast::TypeExprKind::Void)
}

impl FnCx<'_, '_> {
    /// The timer's callback `arg`, which has no name `callback_adapter` calls it by, as the
    /// `exp` the timer takes (module docs). `None` for an arrow that is checked against `exp`
    /// itself.
    pub(super) fn task_value(&mut self, arg: &ast::Expr, exp: TyId) -> Option<hir::Expr> {
        if let Some(arrow) = as_arrow(arg) {
            if !self.gives_no_task(arrow) {
                return None;
            }
        }
        // No comparator or predicate, whose results convert.
        self.std_callback = None;
        let mut value = self.callback_value(arg);
        let args = match self.cx.ty.kind(value.ty).clone() {
            TyKind::FnPtr {
                params, ret, rest, ..
            } if !self.is_task(ret) => {
                let fixed = params.len() - usize::from(rest);
                let required = match &value.kind {
                    H::Closure(c) => {
                        super::callback_sig::required(&self.cx.fn_info(*c).params, rest)
                    }
                    _ => fixed,
                };
                // A timer passes nothing: a parameter gets `undefined`, where it may be that.
                self.admit_undefined(&params[..required])
                    .then(|| vec![Arg::Undefined; required])
            }
            _ if matches!(self.cx.dynamic(value.ty), Some(crate::any::Dynamic::Any)) => {
                value = self.checked_callback(value);
                Some(vec![])
            }
            _ => None,
        };
        let Some(args) = args else {
            // As any argument, converted or refused by the caller.
            return Some(value);
        };
        let shape = Shape::of(0, false);
        let callee = Callee::Value(value, None);
        Some(self.wrap(callee, shape, &Plan::one(args), Wrap::Task, Some(exp)))
    }

    /// The `any` `value`, an error where it is no function: the timer is not made then, as in
    /// Node (std/lang/hooks/timer_callback.velt, demanded here).
    fn checked_callback(&mut self, value: hir::Expr) -> hir::Expr {
        let span = value.span;
        let hook = &HOOKS[hook_index::timer_callback];
        let Some(d) = self.cx.hook_fn(hook, span) else {
            return value;
        };
        let mut report = |s: &mut Self, _: &str, expected: TyId, found: &hir::Expr| {
            s.report_mismatch(expected, found);
        };
        self.call_checked(d, vec![value], span, &mut report)
    }

    /// Is `ret` the promise a timer runs?
    pub(super) fn is_task(&self, ret: TyId) -> bool {
        self.cx.ty.promise_payload(ret) == Some(self.cx.ty.unit)
    }

    /// Does `arrow`, a timer's callback, need a wrapper: it can be called without arguments, and
    /// gives something else than the promise to run?
    fn gives_no_task(&mut self, arrow: &ast::Expr) -> bool {
        let ast::ExprKind::Arrow {
            params,
            ret,
            body,
            is_async,
            ..
        } = &arrow.kind
        else {
            return false;
        };
        let left_out = |p: &ast::ArrowParam| p.optional || p.rest || p.default.is_some();
        let direct = !is_async && self.is_void_task(params, ret.as_deref(), body);
        if direct || !params.iter().all(left_out) {
            return false;
        }
        match ret {
            Some(t) => match self.resolve_quiet(t) {
                Some(t) => !self.is_task(t),
                None => false,
            },
            // An `async` one drops its value when it is checked against the timer's type.
            None => !is_async,
        }
    }
}
