//! `new NativeCallback<F>(closure, options?)` (#2187 step 5, docs/internals/design/c-ffi.md
//! "Native callbacks"): a Velt closure C calls through a function pointer and its user data.
//!
//! `F` is a C function type (`collect::c_sig::c_fn_refusal`) with exactly one parameter of type
//! `CallbackContext`, the user data, written out where the callback is made (not a type
//! parameter). The closure takes `F`'s other parameters, of the same types but a `CStr`'s, a
//! `string`, and returns `F`'s result; what it throws is its own (the trampoline reports it as uncaught).
//! `options` is an object literal: `thread`, a string literal (`"auto"` or `"any"`), and
//! `capacity` and `bytes` (the ring's calls, and its bytes for queued calls' `CStr` copies). With `thread: "any"` the closure may run on C's own threads, so it is written there
//! (an arrow or a top-level function) and no module state is reachable from it, as from an
//! `@export` (`Ctx::c_thunks`).
//!
//! It becomes a call of std's `nativeCallbackOf<F, C>` (std/ffi/native_callback.velt), whose first
//! two arguments are `Intrinsic::NativeCallbackTrampoline` and `NativeCallbackDrain` of the closure
//! (held in a temporary, read as a borrow, never evaluated by them): the C functions lowering
//! builds for `F` and the closure's type `C` (velt_vir `lower/c_callback.rs`). The closure moves
//! into the call, which transfers it as a channel send does. Its last argument is where the
//! callback is made (`Intrinsic::SourceLocation` of the `new`), which the stops of its misuse
//! name (#4633).

use velt_common::{std_hook, Diagnostic, Span};
use velt_syntax::ast;

use crate::body::{FnCx, LocalKind, Want};
use crate::ctx::Item;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, Lit, TyId, TyKind, UseMode};

const NATIVE_CALLBACK: &str = velt_common::std_item!(ffi_native_callback, "NativeCallback");
const CALLBACK_TARGET: &str = velt_common::std_item!(ffi_callback_context, "CallbackTarget");
const C_STR_TARGET: &str = velt_common::std_item!(ffi_c_str, "CStrTarget");

/// A ring's calls when `capacity` isn't given.
const CAPACITY: u128 = 1024;
/// A ring's bytes for queued calls' `CStr` copies when `bytes` isn't given (64 KiB).
const BYTES: u128 = 65536;

impl crate::ctx::Ctx<'_> {
    /// Is `t` velt/ffi's `CallbackContext` (`Ptr<CallbackTarget>`)?
    pub(crate) fn is_callback_context(&self, t: TyId) -> bool {
        self.is_ptr_to(t, CALLBACK_TARGET)
    }

    /// Is `t` velt/ffi's `CStr` (`Ptr<CStrTarget>`), a `const char *` C passes?
    pub(crate) fn is_c_str(&self, t: TyId) -> bool {
        self.is_ptr_to(t, C_STR_TARGET)
    }

    /// Is `t` a `CStr` or `CStr | null`, whose Velt side takes a `string` copy (or `null`)?
    pub(crate) fn is_c_str_or_null(&self, t: TyId) -> bool {
        match self.ty.kind(t) {
            TyKind::Option(inner, _) => self.is_c_str(*inner),
            _ => self.is_c_str(t),
        }
    }

    fn is_ptr_to(&self, t: TyId, target: &str) -> bool {
        match self.ty.kind(t) {
            TyKind::Ptr(p) => match self.ty.kind(*p) {
                TyKind::Adt(d, _) => self.adt(*d).is_some_and(|a| a.qual_name == target),
                _ => false,
            },
            _ => false,
        }
    }

    /// The type a Velt function takes where a C function type `F` has parameter type `t`: a
    /// `string` for a `CStr` (copied before the call), `string | null` for a `CStr | null`, else
    /// `t` itself.
    pub(crate) fn c_param_in_velt(&mut self, t: TyId) -> TyId {
        if self.is_c_str(t) {
            return self.ty.str_;
        }
        match *self.ty.kind(t) {
            TyKind::Option(inner, n) if self.is_c_str(inner) => {
                let s = self.ty.str_;
                self.ty.option_of(s, n)
            }
            _ => t,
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
        // `c_fn_refusal` lets type parameters through (a `CFunction<F>` in a generic signature),
        // but a callback's trampoline and drain are built here, for `F`'s own signature: `F` and
        // each of its parameter and result types are written out.
        if super::iface_adapt::has_params(self.cx, f) {
            let shown = self.cx.display(f);
            self.cx.error(
                Diagnostic::error(format!("`new NativeCallback<{shown}>` needs a C function type written out, without type parameters"), written.span)
                    .with_note("C calls the callback with one signature, which is built where it is made: write the C function type here (`new NativeCallback<Each>(closure)`), not in a generic function"),
            );
            return None;
        }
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
            .map(|(_, &t)| self.cx.c_param_in_velt(t))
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
        let (any, capacity, bytes) = self.native_callback_options(options)?;
        // The ring's bytes for queued calls' `CStr` copies: none where `F` takes none.
        let strings = params.iter().any(|&t| self.cx.is_c_str_or_null(t));
        let bytes = match strings {
            true => bytes,
            false => self.mk(
                H::Lit(Lit::Int(velt_common::U128::new(0))),
                self.cx.ty.usize,
                written.span,
            ),
        };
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
                .with_note("it takes the C function's parameters but its `CallbackContext` (a `CStr` as a `string`, the others of the same types), and returns its result"),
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
        let ctx_lit = self.mk(
            H::Lit(Lit::Int(velt_common::U128::new(ctx as u128))),
            usize_ty,
            at,
        );
        let entry = |s: &mut Self, i: Intrinsic| {
            let held = s.mk(H::Local(local, UseMode::Borrow), c, at);
            s.intrinsic(i, vec![held, ctx_lit.clone()], usize_ty, at)
        };
        let tramp = entry(self, Intrinsic::NativeCallbackTrampoline);
        let drain = entry(self, Intrinsic::NativeCallbackDrain);
        let queueable = matches!(self.cx.ty.kind(ret), TyKind::Unit);
        // Where the callback is made, which the stops of its misuse name (#4633).
        let site = H::Call {
            callee: Callee::Intrinsic(Intrinsic::SourceLocation),
            args: vec![],
        };
        let str_ty = self.cx.ty.str_;
        let site = self.mk(site, str_ty, span);
        let call_args = vec![
            tramp,
            drain,
            self.mk(H::Local(local, UseMode::Move), c, at),
            self.mk(H::Lit(Lit::Bool(any)), bool_ty, at),
            self.mk(H::Lit(Lit::Bool(queueable)), bool_ty, at),
            capacity,
            self.mk(
                H::Lit(Lit::Int(velt_common::U128::new(taken.len() as u128))),
                usize_ty,
                at,
            ),
            bytes,
            site,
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

    /// `options`' `thread` (true for `"any"`), `capacity` and `bytes` (each a `usize`), or `None`
    /// when reported.
    fn native_callback_options(
        &mut self,
        options: Option<&ast::Expr>,
    ) -> Option<(bool, hir::Expr, hir::Expr)> {
        let usize_ty = self.cx.ty.usize;
        let mut any = false;
        let mut capacity = None;
        let mut bytes = None;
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
                        "a `NativeCallback`'s options are `thread`, `capacity` and `bytes`",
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
                    "bytes" => bytes = Some(self.expr_coerce(value, usize_ty, Want::Move)),
                    _ => {
                        self.cx.err(format!("`{name}` is no option of a `NativeCallback`: `thread`, `capacity` and `bytes` are"), value.span);
                        return None;
                    }
                }
            }
        }
        let span = options.map_or(Span::default(), |o| o.span);
        let capacity = capacity.unwrap_or_else(|| {
            self.mk(
                H::Lit(Lit::Int(velt_common::U128::new(CAPACITY))),
                usize_ty,
                span,
            )
        });
        let bytes = bytes.unwrap_or_else(|| {
            self.mk(
                H::Lit(Lit::Int(velt_common::U128::new(BYTES))),
                usize_ty,
                span,
            )
        });
        Some((any, capacity, bytes))
    }
}

/// A `name: value` property of an object literal.
fn prop(p: &ast::ObjectProp) -> Option<(String, &ast::Expr)> {
    match p {
        ast::ObjectProp::KeyValue(key, value) => Some((key.name.clone(), value)),
        _ => None,
    }
}
