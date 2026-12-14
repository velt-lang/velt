//! C function pointers, `CFunction<F>` (#2187 step 5, docs/internals/design/c-ffi.md "Function
//! pointers"): the type is `TyKind::Ptr` of the function type `F` (`ffi_ptr.rs`), so it is one word
//! and `CFunction<F> | null` is the same word with 0 as `null`.
//!
//! - **Making one**: a top-level function, or an arrow that captures nothing, where a
//!   `CFunction<F>` is expected converts to `Intrinsic::CFunctionOf` of it. Its parameters are
//!   `F`'s, or the first of them (an arrow may leave out trailing ones, as in TypeScript; C passes
//!   them all and the C function lowering builds ignores the rest); its result is `F`'s. What it
//!   throws is its own: the C function reports it as uncaught. It may run on any thread, so no
//!   module state is reachable from it (`module_state_reach.rs`, as for `@export`).
//! - **Calling one** (`f(a, b)`, `f` a `CFunction<F>`) needs unsafe code, and is
//!   `Intrinsic::CFunctionCall` of `f` and the arguments.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::FnKind;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};

/// Where a `CFunction` may come from, for the errors' note.
const SOURCES: &str = "a C function pointer is made from a top-level function, a static method, or an arrow function that captures nothing; a closure with captured state is a `NativeCallback`'s (velt/ffi)";

impl FnCx<'_, '_> {
    /// `h`, a function value, where `exp` (a `CFunction<F>`, or one that may be `null`) is
    /// expected: the C function of the function it names. `Err(h)` when `h` is no function value,
    /// for the ordinary mismatch; a function value that can't convert is reported here.
    pub(super) fn c_function_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(f) = self.cx.c_fn_pointee(exp) else {
            return Err(h);
        };
        let generic = self.cx.is_generic_fn(h.ty);
        if !generic
            && !matches!(
                self.cx.ty.kind(h.ty),
                TyKind::FnPtr { .. } | TyKind::Closure(_)
            )
        {
            return Err(h);
        }
        let span = h.span;
        let def = match &h.kind {
            H::FnRef(d, targs) if targs.is_empty() || generic => *d,
            H::Closure(d) => *d,
            _ => {
                let what = match generic {
                    true => "a generic function can't be a C function pointer: C calls one function, with one signature",
                    false => "only a function named or written here converts to a C function pointer: a function value held in a variable, or declared in a body, doesn't",
                };
                self.cx
                    .error(Diagnostic::error(what, span).with_note(SOURCES));
                return Ok(self.error_expr(span));
            }
        };
        if let Some(why) = self.c_function_refusal(def, &h) {
            self.cx
                .error(Diagnostic::error(why, span).with_note(SOURCES));
            return Ok(self.error_expr(span));
        }
        if let Some(why) = self.c_function_mismatch(h.ty, f) {
            let (have, want) = (self.cx.display(h.ty), self.cx.display(f));
            // A `CStr` parameter reads the same as the `Ptr` it is: the headline shows the Velt
            // function type C's calls need too (`(string) => i32`).
            let velt = self.velt_fn_of_c(f);
            let headline = match velt != f {
                true => format!(
                    "`{have}` can't be called as the C function type `{want}`: C calls a `{}`",
                    self.cx.display(velt)
                ),
                false => format!("`{have}` is not a C function of type `{want}`"),
            };
            self.cx
                .error(Diagnostic::error(headline, span).with_note(why));
            return Ok(self.error_expr(span));
        }
        self.cx.c_thunks.push((def, span));
        let ptr = self.cx.ty.intern(TyKind::Ptr(f));
        let made = self.intrinsic(Intrinsic::CFunctionOf, vec![h], ptr, span);
        match ptr == exp {
            true => Ok(made),
            false => Ok(self.coerce(made, exp)),
        }
    }

    /// Why function `def` (named or written as `h`) can't be called by C, if it can't.
    fn c_function_refusal(&mut self, def: hir::DefId, h: &hir::Expr) -> Option<String> {
        let info = self.cx.fn_info(def);
        let (is_async, is_generator, generic) = (
            info.is_async,
            info.is_generator,
            !info.generics.names.is_empty(),
        );
        if let H::FnRef(..) = h.kind {
            let why = match info.kind {
                FnKind::Extern => Some("a declared function has no Velt body for C to call"),
                // A static method takes no `this`: called as a top-level function is.
                FnKind::Free | FnKind::Static => None,
                _ => Some(
                    "a method needs its object: C calls a top-level function or a static method",
                ),
            };
            if let Some(why) = why {
                return Some(format!(
                    "this function can't be a C function pointer: {why}"
                ));
            }
        }
        if is_async {
            return Some(
                "an async function can't be a C function pointer: C can't await its promise".into(),
            );
        }
        if is_generator {
            return Some("a generator can't be a C function pointer: C can't resume it".into());
        }
        if generic {
            return Some("a generic function can't be a C function pointer: C calls one function, with one signature".into());
        }
        if let Some(hir::Def::Fn(f)) = self.cx.defs.get(def.0 as usize).and_then(Option::as_ref) {
            if let Some(c) = f.captures.first() {
                let name = f
                    .body
                    .locals
                    .get(c.inner.0 as usize)
                    .map(|l| l.name.clone());
                let name = name.unwrap_or_default();
                return Some(format!(
                    "this arrow function captures `{name}`, so it can't be a C function pointer"
                ));
            }
        }
        None
    }

    /// The Velt function type C function type `f` calls: its `CStr` parameters as `string`s.
    fn velt_fn_of_c(&mut self, f: TyId) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(f).clone()
        else {
            return f;
        };
        let params = params.iter().map(|&p| self.cx.c_param_in_velt(p)).collect();
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }

    /// Why a function of type `have` can't be called as the C function type `want`, if it can't:
    /// its parameters are a prefix of `want`'s, of the same types, and its result is `want`'s.
    fn c_function_mismatch(&mut self, have: TyId, want: TyId) -> Option<String> {
        let (wp, wr) = match self.cx.ty.kind(want) {
            TyKind::FnPtr { params, ret, .. } => (params.clone(), *ret),
            _ => return None,
        };
        let (hp, hr) = match self.cx.ty.kind(have) {
            TyKind::FnPtr {
                params, ret, rest, ..
            } => {
                if *rest {
                    return Some("C passes each argument: a rest parameter can't take them".into());
                }
                (params.clone(), *ret)
            }
            _ => return None,
        };
        if hp.len() > wp.len() {
            return Some(format!(
                "C passes {} argument(s), and the function takes {}",
                wp.len(),
                hp.len()
            ));
        }
        for (k, (h, w)) in hp.iter().zip(&wp).enumerate() {
            if self.cx.is_c_str(*w) && *h != self.cx.ty.str_ {
                return Some(format!(
                    "C passes a `CStr` as argument {}, which a Velt function takes as a `string`: this one takes a `{}`",
                    k + 1,
                    self.cx.display(*h)
                ));
            }
            let w = &self.cx.c_param_in_velt(*w);
            if h != w {
                return Some(format!(
                    "C passes `{}` as argument {}, and the function takes `{}`: the types must be the same",
                    self.cx.display(*w),
                    k + 1,
                    self.cx.display(*h)
                ));
            }
        }
        if hr != wr {
            return Some(format!(
                "C expects `{}` back, and the function returns `{}`: the types must be the same",
                self.cx.display(wr),
                self.cx.display(hr)
            ));
        }
        None
    }

    /// `f(args)` where `f` is a C function pointer (`CFunction<F>`), in unsafe code. `None` when
    /// `f` is no C function pointer.
    pub(super) fn c_function_call(
        &mut self,
        f: hir::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(fty) = self.cx.c_fn_pointee(f.ty) else {
            return Err(f);
        };
        if !matches!(self.cx.ty.kind(f.ty), TyKind::Ptr(_)) {
            let shown = self.cx.display(f.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("this C function pointer may be `null` (it has type `{shown}`)"),
                    f.span,
                )
                .with_note("check it first: `if (f !== null) { … }`"),
            );
            self.check_args_loose(args);
            return Ok(self.error_expr(span));
        }
        let TyKind::FnPtr { params, ret, .. } = self.cx.ty.kind(fty).clone() else {
            return Err(f);
        };
        self.check_unsafe_c_function_call(span);
        if args.len() != params.len() {
            self.cx.err(
                format!(
                    "this C function takes {} argument(s), but {} were supplied",
                    params.len(),
                    args.len()
                ),
                span,
            );
            self.check_args_loose(args);
            return Ok(self.error_expr(span));
        }
        let mut all = vec![f];
        for (a, p) in args.iter().zip(&params) {
            let outer =
                (self.c_handle_arg).replace((a.span, super::native_handle_args::CCall::Pointer));
            all.push(self.expr_coerce(a, *p, crate::body::Want::Move));
            self.c_handle_arg = outer;
        }
        let kind = H::Call {
            callee: Callee::Intrinsic(Intrinsic::CFunctionCall),
            args: all,
        };
        Ok(self.mk(kind, ret, span))
    }
}
