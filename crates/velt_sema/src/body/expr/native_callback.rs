//! `new NativeCallback<F>(closure, options?)` (#2187 step 5, docs/internals/design/c-ffi.md
//! "Native callbacks"): a Velt closure C calls through a function pointer and its user data.
//!
//! `F` is a C function type (`collect::c_sig::c_fn_refusal`) with exactly one parameter of type
//! `CallbackContext`, the user data. The closure takes `F`'s other parameters, of the same types,
//! and returns `F`'s result; what it throws is its own (the trampoline reports it as uncaught).
//! `options` is an object literal: `thread`, a string literal (`"auto"` or `"any"`), and
//! `capacity`. With `thread: "any"` the closure may run on C's own threads, so it is written there
//! (an arrow or a top-level function) and no module state is reachable from it, as from an
//! `@export` (`Ctx::c_thunks`).
//!
//! It becomes a call of std's `nativeCallbackOf<F, C>` (std/ffi/native_callback.velt), whose first
//! two arguments are `Intrinsic::NativeCallbackTrampoline` and `NativeCallbackDrain` of the closure
//! (held in a temporary, read as a borrow, never evaluated by them): the C functions lowering
//! builds for `F` and the closure's type `C` (velt_vir `lower/c_callback.rs`). The closure moves
//! into the call, which transfers it as a channel send does.

use velt_common::{std_hook, Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Item;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, Lit, TyId, TyKind, UseMode};

const NATIVE_CALLBACK: &str = velt_common::std_item!(ffi_native_callback, "NativeCallback");
const CALLBACK_TARGET: &str = velt_common::std_item!(ffi_callback_context, "CallbackTarget");

/// A ring's calls when `capacity` isn't given.
const CAPACITY: u128 = 1024;

impl crate::ctx::Ctx<'_> {
    /// Is `t` velt/ffi's `CallbackContext` (`Ptr<CallbackTarget>`)?
    pub(crate) fn is_callback_context(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Ptr(p) => match self.ty.kind(*p) {
                TyKind::Adt(d, _) => self.adt(*d).is_some_and(|a| a.qual_name == CALLBACK_TARGET),
                _ => false,
            },
            _ => false,
        }
    }
}

impl FnCx<'_, '_> {
    /// `new NativeCallback<F>(args)`, when class `d` is velt/ffi's `NativeCallback` and this is not
    /// its own module (whose factory constructs it from a key).
    pub(super) fn native_callback_new(
        &mut self,
        d: DefId,
        targs: Option<&[ast::TypeExpr]>,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        if self
            .cx
            .adt(d)
            .is_none_or(|a| a.qual_name != NATIVE_CALLBACK)
            || self.cx.scopes[self.module].is_std
        {
            return None;
        }
        let mut checked = false;
        let h = self.native_callback_checked(d, targs, args, span, &mut checked);
        Some(h.unwrap_or_else(|| {
            // Arguments not checked yet are, for their own errors; a closure without the type
            // its parameters take from `F` is not (it would only add "annotations needed").
            if !checked {
                for a in args.iter().skip(1) {
                    self.expr(a, None, Want::Move);
                }
            }
            self.error_expr(span)
        }))
    }

    fn native_callback_checked(
        &mut self,
        d: DefId,
        targs: Option<&[ast::TypeExpr]>,
        args: &[ast::Expr],
        span: Span,
        checked: &mut bool,
    ) -> Option<hir::Expr> {
        let Some([written]) = targs else {
            self.cx.error(
                Diagnostic::error("`new NativeCallback` needs its C function type: `new NativeCallback<F>(closure)`", span)
                    .with_note("`F` is the C callback's type, with a `CallbackContext` parameter for its user data"),
            );
            return None;
        };
        let f = self.resolve(written);
        if let Some(why) = crate::collect::c_sig::c_fn_refusal(self.cx, f) {
            let shown = self.cx.display(f);
            self.cx.error(
                Diagnostic::error(format!("`{shown}` is not a C function type"), written.span)
                    .with_note(why),
            );
            return None;
        }
        let TyKind::FnPtr { params, ret, .. } = self.cx.ty.kind(f).clone() else {
            return None;
        };
        let contexts: Vec<usize> = (0..params.len())
            .filter(|&k| self.cx.is_callback_context(params[k]))
            .collect();
        let [ctx] = contexts[..] else {
            let shown = self.cx.display(f);
            self.cx.error(
                Diagnostic::error(
                    format!("`{shown}` has {} `CallbackContext` parameters; a `NativeCallback`'s type has one", contexts.len()),
                    written.span,
                )
                .with_note("it is the user data C passes back (`void *user_data`), which says which closure runs; a C API without one takes a `CFunction` of a top-level function"),
            );
            return None;
        };
        let (closure_arg, options) = match args {
            [c] => (c, None),
            [c, o] => (c, Some(o)),
            _ => {
                self.cx.err(
                    format!("`new NativeCallback<F>` takes a closure and options, but {} arguments were supplied", args.len()),
                    span,
                );
                return None;
            }
        };
        let taken: Vec<TyId> = (params.iter().enumerate())
            .filter(|&(k, _)| k != ctx)
            .map(|(_, &t)| t)
            .collect();
        // What the closure throws is its own: the hint leaves it to be inferred.
        let hint = self.cx.ty.intern(TyKind::FnPtr {
            params: taken.clone(),
            ret,
            throws: self.cx.ty.error,
            rest: false,
        });
        let closure = self.expr(closure_arg, Some(hint), Want::Move);
        *checked = true;
        let (any, capacity) = self.native_callback_options(options)?;
        let c = closure.ty;
        let matches = match self.cx.ty.kind(c) {
            TyKind::FnPtr {
                params: cp,
                ret: cr,
                rest: false,
                ..
            } => *cp == taken && *cr == ret,
            _ => false,
        };
        if !matches {
            let shown = self.cx.ty.intern(TyKind::FnPtr {
                params: taken.clone(),
                ret,
                throws: self.cx.ty.never,
                rest: false,
            });
            let (have, want) = (self.cx.display(c), self.cx.display(shown));
            self.cx.error(
                Diagnostic::error(
                    format!("a `NativeCallback<{}>`'s closure is a `{want}`, not a `{have}`", self.cx.display(f)),
                    closure.span,
                )
                .with_note("it takes the C function's parameters but its `CallbackContext`, of the same types, and returns its result"),
            );
            return None;
        }
        if any {
            match &closure.kind {
                H::Closure(def) | H::FnRef(def, _) => {
                    self.cx.any_thread_callbacks.push((*def, closure.span))
                }
                _ => {
                    self.cx.error(
                        Diagnostic::error("with `thread: \"any\"`, a `NativeCallback`'s closure is written here", closure.span)
                            .with_note("it may run on C's own threads, where no module state is reachable: an arrow function or a top-level function written here is checked for it"),
                    );
                    return None;
                }
            }
        }
        self.cx.native_callbacks.push(span);
        let Some(Item::Def(make)) = self.cx.std_def(std_hook!(ffi_native_callback_of)) else {
            self.cx
                .err("ICE: velt/ffi's `nativeCallbackOf` is not loaded", span);
            return None;
        };
        let at = closure.span;
        let local = self.new_local("<callback>", c, false, at, LocalKind::Temp);
        let lets = vec![hir::Stmt {
            kind: hir::StmtKind::Let {
                local,
                init: Some(closure),
            },
            span: at,
        }];
        let (usize_ty, bool_ty) = (self.cx.ty.usize, self.cx.ty.bool_);
        let ctx_lit = self.mk(H::Lit(Lit::Int(ctx as u128)), usize_ty, at);
        let entry = |s: &mut Self, i: Intrinsic| {
            let held = s.mk(H::Local(local, UseMode::Borrow), c, at);
            s.intrinsic(i, vec![held, ctx_lit.clone()], usize_ty, at)
        };
        let tramp = entry(self, Intrinsic::NativeCallbackTrampoline);
        let drain = entry(self, Intrinsic::NativeCallbackDrain);
        let queueable = matches!(self.cx.ty.kind(ret), TyKind::Unit);
        let call_args = vec![
            tramp,
            drain,
            self.mk(H::Local(local, UseMode::Move), c, at),
            self.mk(H::Lit(Lit::Bool(any)), bool_ty, at),
            self.mk(H::Lit(Lit::Bool(queueable)), bool_ty, at),
            capacity,
            self.mk(H::Lit(Lit::Int(taken.len() as u128)), usize_ty, at),
        ];
        let ty = self.cx.ty.intern(TyKind::Adt(d, vec![f]));
        let call = self.mk(
            H::Call {
                callee: Callee::Def(make, vec![f, c]),
                args: call_args,
            },
            ty,
            span,
        );
        Some(self.with_lets(lets, call))
    }

    /// `options`' `thread` (true for `"any"`) and `capacity` (a `usize`), or `None` when reported.
    fn native_callback_options(
        &mut self,
        options: Option<&ast::Expr>,
    ) -> Option<(bool, hir::Expr)> {
        let usize_ty = self.cx.ty.usize;
        let mut any = false;
        let mut capacity = None;
        if let Some(o) = options {
            let ast::ExprKind::Object(props) = &o.kind else {
                self.cx.error(
                    Diagnostic::error("a `NativeCallback`'s options are an object literal", o.span)
                        .with_note("`{ thread: \"any\", capacity: 256 }`: how it runs is decided where it is made"),
                );
                return None;
            };
            for p in props {
                let Some((name, value)) = prop(p) else {
                    self.cx.err(
                        "a `NativeCallback`'s options are `thread` and `capacity`",
                        o.span,
                    );
                    return None;
                };
                match name.as_str() {
                    "thread" => match &value.kind {
                        ast::ExprKind::Lit(ast::Lit::Str(s)) if s == "any" || s == "auto" => {
                            any = s == "any"
                        }
                        _ => {
                            self.cx
                                .err("`thread` is written `\"auto\"` or `\"any\"`", value.span);
                            return None;
                        }
                    },
                    "capacity" => capacity = Some(self.expr_coerce(value, usize_ty, Want::Move)),
                    _ => {
                        self.cx.err(format!("`{name}` is no option of a `NativeCallback`: `thread` and `capacity` are"), value.span);
                        return None;
                    }
                }
            }
        }
        let span = options.map_or(Span::default(), |o| o.span);
        let capacity =
            capacity.unwrap_or_else(|| self.mk(H::Lit(Lit::Int(CAPACITY)), usize_ty, span));
        Some((any, capacity))
    }
}

/// A `name: value` property of an object literal.
fn prop(p: &ast::ObjectProp) -> Option<(String, &ast::Expr)> {
    match p {
        ast::ObjectProp::KeyValue(key, value) => Some((key.name.clone(), value)),
        _ => None,
    }
}
