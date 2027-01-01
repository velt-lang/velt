//! `hookCall("role", args…)` (std/lang/intrinsics/hook_call.velt): std code calling a function hook
//! of velt_common's `std_hooks.rs` by its role, without importing its module. The call demands
//! the module (`Ctx::demand_std`), as #2161 (a1) loads a module the check finds needed, and is
//! then an ordinary call of the hook's definition, checked against its declaration: the result is
//! a plain call, so lowering knows nothing of it. A prelude method can so reach code that is
//! loaded only by the programs that call the method (#2198); `@hook` (#2203 step 3) can replace
//! it without a change of behaviour. A prebuilt hook (velt_common `std_hooks/prebuilt.rs`) whose
//! module's object the build links is a call of a declared function instead, as a runtime extern
//! is: its module is not loaded.

use velt_common::hook_sig::Sig;
use velt_common::std_hooks::HOOKS;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// `hookCall(role, args…)`: the call of the hook `role` with `args`, or an error.
    pub(super) fn hook_call(
        &mut self,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let Some((first, rest)) = args.split_first() else {
            return self.hook_call_error("`hookCall` needs the hook's role first", span, args);
        };
        let ast::ExprKind::Lit(ast::Lit::Str(role)) = &first.kind else {
            return self.hook_call_error(
                "the role of `hookCall` must be a string literal",
                first.span,
                args,
            );
        };
        let Some(index) = HOOKS.iter().position(|h| h.name == role.as_str()) else {
            let msg = format!("`{role}` is no hook of velt_common's `std_hooks.rs`");
            return self.hook_call_error(&msg, first.span, args);
        };
        let h = &HOOKS[index];
        if !matches!(h.sig, Sig::Fn(_)) {
            let msg = format!("the hook `{role}` is not a function");
            return self.hook_call_error(&msg, first.span, args);
        }
        // `deepEqual` of a proxy (std/lang/hooks/proxy_equal.velt, #4274): only a program that has
        // loaded `Proxy` can hold one (std/prelude/global/proxy_record.velt). Elsewhere the call is
        // `false`, so no loading of std (on demand, up front or checked whole) demands the
        // module, which would load `Proxy` and change how every operation on `any` is lowered.
        // `JSON.stringify`'s writer of a proxy comes with a program that names `Proxy` too
        // (std/prelude/global/proxy_record.velt), not with std's own use of it for object views.
        let absent = h.module() == velt_common::std_module!(lang_hooks_proxy_json)
            && crate::collect::exports::std_module(self.cx, h.module()).is_none();
        // So is `Array.isArray` of a proxy, which std asks beside its own.
        let of_proxies = matches!(h.name, "deep_eq_proxy" | "any_is_array_proxy");
        if absent || of_proxies && !self.uses_proxy() {
            self.check_args_loose(rest);
            return self.mk(
                hir::ExprKind::Lit(hir::Lit::Bool(false)),
                self.cx.ty.bool_,
                span,
            );
        }
        let name = h.item.to_string();
        // Not loaded: the live walk loads it once live code calls it (`lazy_std/hook_stubs.rs`).
        let loaded = crate::collect::exports::std_module(self.cx, h.module()).is_some();
        if !loaded {
            // Prebuilt, its module's object linked: a call of the declared function, the module
            // never loaded (`lazy_std/hook_stubs.rs` `declared`).
            if let Some(d) = crate::body::lazy_std::declared_hook(self.cx, index, self.module) {
                return self.fn_call(d, &name, type_args, rest, exp, span);
            }
            if let Some(stub) =
                crate::body::lazy_std::hook_stub(self.cx, index, self.module, first.span)
            {
                return self.fn_call(stub, &name, type_args, rest, exp, span);
            }
        }
        if self.defers_hook(h) {
            // Checked whether or not it is live: the module is demanded once it is.
            if let Some(d) = self.body_def {
                self.cx.lazy.defer_hook_call(d, index);
            }
            self.check_args_loose(rest);
            return self.error_expr(span);
        }
        // Demanded; std without it after that is an ICE (reported by `hook_fn`).
        let Some(d) = self.cx.hook_fn(h, first.span) else {
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        self.fn_call(d, &name, type_args, rest, exp, span)
    }

    /// Is this body checked whether or not it is live (the editor's analysis checks every body; a
    /// check without a load callback cannot add the module), with hook `h`'s module not loaded?
    /// Then the call is left unchecked and its module demanded only if the body is live
    /// (`lazy_std::hook_stubs`'s `demand_hook_calls`), as `velt check` would.
    fn defers_hook(&mut self, h: &velt_common::std_hooks::Hook) -> bool {
        let loaded = self.cx.std_def(h.qualified()).is_some();
        !loaded && (self.cx.lazy.check_all || self.cx.loads.is_none())
    }

    /// Reports `msg` at `span` and checks `args` loosely; an error expression.
    fn hook_call_error(&mut self, msg: &str, span: Span, args: &[ast::Expr]) -> hir::Expr {
        self.cx.error(Diagnostic::error(msg, span));
        self.check_args_loose(args);
        self.error_expr(span)
    }
}
