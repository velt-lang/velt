//! A `NativeHandle<T>` passed for a C function's `Ptr<T>` parameter (#2187 step 6,
//! docs/internals/design/c-ffi.md "Native objects"): the argument stays the handle, and lowering
//! enters it for the call and leaves it after (velt_vir `lower/c_call.rs`), so the object it holds
//! is never released under the call. Entering a closed handle throws `HandleClosed`, which the
//! call may now throw.
//!
//! Only the argument itself converts ([`FnCx::c_handle_arg`], by its span), and only where it
//! would otherwise be a type error, so every other argument is checked as before.
//!
//! A call of an async C function given a handle (#4977) calls its wrapper that takes handles
//! instead (`collect::c_async::handles_name`), each pointer argument held for the call
//! ([`FnCx::c_async_handles`], std/ffi/held_ptr.velt): a handle entered in the caller's statement
//! (`heldHandle`, which throws `HandleClosed`), any other pointer as it is (`heldPtr`,
//! `heldPtrOrNull`). The pool's closure owns the holds and leaves each handle when C returns, or
//! when it is dropped unrun.

use velt_common::Diagnostic;

use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::ThrowSrc;
use crate::hir::{self, Callee, ExprKind as H, TyId, TyKind};

/// std's `NativeHandle` (std/ffi/native_handle.velt).
const NATIVE_HANDLE: &str = velt_common::std_item!(ffi_native_handle, "NativeHandle");
/// std's `HandleClosed` (std/ffi/handle_closed.velt).
const HANDLE_CLOSED: &str = velt_common::std_item!(ffi_handle_closed, "HandleClosed");
/// velt/ffi's `HeldPtr<T>` and the functions that make one (std/ffi/held_ptr.velt).
const HELD_PTR: &str = velt_common::std_item!(ffi_held_ptr, "HeldPtr");
const HELD_HANDLE: &str = velt_common::std_item!(ffi_held_ptr, "heldHandle");
const HELD_PTR_FN: &str = velt_common::std_item!(ffi_held_ptr, "heldPtr");
const HELD_PTR_OR_NULL: &str = velt_common::std_item!(ffi_held_ptr, "heldPtrOrNull");

/// The C function a call about to be checked calls, if any ([`FnCx::c_args`]), and the one an
/// argument is checked for ([`FnCx::c_handle_arg`]): only a `declare c` function's own call
/// takes a handle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CCall {
    /// Not a C function.
    #[default]
    No,
    /// A `declare c` function.
    Declared,
    /// A `declare c async` function: the call runs on the library's pool after its statement
    /// (#4977).
    Async,
    /// A C function pointer called through a `CFunction`.
    Pointer,
}

impl FnCx<'_, '_> {
    /// The C function, if any, that a call of function `d` calls: a `declare c` import, or the
    /// function a `declare c async` declares (`collect::c_async`, by the declaration's name).
    pub(super) fn c_call_of(&self, d: hir::DefId) -> CCall {
        let info = self.cx.fn_info(d);
        if info.c.is_some() {
            CCall::Declared
        } else if self.cx.c_async_fns.contains(&info.name_span) {
            CCall::Async
        } else {
            CCall::No
        }
    }

    /// Is `t` a C function's pointer parameter's type: `Ptr<T>` or `Ptr<T> | null`?
    pub(super) fn is_c_ptr(&self, t: TyId) -> bool {
        self.c_pointee(t).is_some()
    }

    /// The `T` of `Ptr<T>` or `Ptr<T> | null`.
    fn c_pointee(&self, t: TyId) -> Option<TyId> {
        match self.cx.ty.kind(t) {
            TyKind::Ptr(p) => Some(*p),
            TyKind::Option(inner, _) => match self.cx.ty.kind(*inner) {
                TyKind::Ptr(p) => Some(*p),
                _ => None,
            },
            _ => None,
        }
    }

    /// `h`, a `NativeHandle<T>` (or an object of a class extending one, as its `NativeHandle<T>`)
    /// passed as the argument being checked for a C function's `Ptr<T>` parameter (`exp`);
    /// `Err(h)` for any other value or place.
    pub(super) fn native_handle_arg(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(pointee) = self.c_pointee(exp) else {
            return Err(h);
        };
        let Some((handle, held)) = self.handle_of(h.ty) else {
            return Err(h);
        };
        let here = self.c_handle_arg.filter(|(at, _)| *at == h.span);
        let takes = matches!(here, Some((_, CCall::Declared | CCall::Async)));
        if !takes || held != pointee {
            let (have, want) = (self.cx.display(h.ty), self.cx.display(exp));
            let why = match here {
                Some((_, CCall::Declared | CCall::Async)) => {
                    format!("the handle's pointer is a `Ptr<{}>`", self.cx.display(held))
                }
                Some((_, CCall::Pointer)) => {
                    "a call through a `CFunction` doesn't take a handle".to_string()
                }
                Some((_, CCall::No)) | None => {
                    "here it is a value of its own, not a pointer".to_string()
                }
            };
            self.cx.error(
                Diagnostic::error(format!("`{have}` can't be passed for a `{want}`: {why}"), h.span)
                    .with_note("a `NativeHandle<T>` passes only as the argument of a C function's `Ptr<T>` parameter, entered for the call; `handle.use(p => …)` lends its pointer to other code"),
            );
            return Ok(h);
        }
        if let Some(Item::Def(d)) = self.cx.std_def(HANDLE_CLOSED) {
            let closed = self.cx.ty.intern(TyKind::Adt(d, vec![]));
            self.throw_src(ThrowSrc::Direct(closed, h.span));
        }
        if handle == h.ty {
            return Ok(h);
        }
        // A class extending `NativeHandle<T>`: its object as the handle it is (lowering reads
        // the handle's block).
        let span = h.span;
        Ok(self.mk(H::Upcast(Box::new(h)), handle, span))
    }

    /// The wrapper that takes handles and its arguments, for a call of async C function `d` with
    /// checked arguments `args` when one of them is a handle (`native_handle_arg`): each pointer
    /// argument held for the call. `None` (the call stays) when no argument is a handle, or when
    /// it was reported.
    pub(super) fn c_async_handles(
        &mut self,
        d: hir::DefId,
        args: &[hir::Expr],
    ) -> Option<(hir::DefId, Vec<hir::Expr>)> {
        if self.c_call_of(d) != CCall::Async || !args.iter().any(|a| self.is_handle(a.ty)) {
            return None;
        }
        let info = self.cx.fn_info(d);
        let (module, span) = (info.module, info.name_span);
        let short = info.name.rsplit("::").next().unwrap_or(&info.name);
        let name = crate::collect::c_async::handles_name(short);
        let found = match self.cx.scopes[module].items.get(&name) {
            Some(Item::Def(v)) => Some(*v),
            _ => None,
        };
        let Some(v) = found else {
            // No parameter is written `Ptr<T>`: the handle's is written another way.
            if let Some(a) = args.iter().find(|a| self.is_handle(a.ty)) {
                let at = a.span;
                self.aliased_handle_param(at);
            }
            return None;
        };
        let held_ty = match self.cx.std_def(HELD_PTR) {
            Some(Item::Def(h)) => h,
            _ => {
                self.cx.err("ICE: velt/ffi's `HeldPtr` is not loaded", span);
                return None;
            }
        };
        let params: Vec<TyId> = self.cx.fn_info(v).params.iter().map(|p| p.ty).collect();
        let mut out = Vec::with_capacity(args.len());
        for (a, &p) in args.iter().zip(&params) {
            let pointee = match self.cx.ty.kind(p) {
                TyKind::Adt(h, targs) if *h == held_ty => targs.first().copied(),
                _ => None,
            };
            let Some(t) = pointee else {
                if self.is_handle(a.ty) {
                    self.aliased_handle_param(a.span);
                    return None;
                }
                out.push(a.clone());
                continue;
            };
            let make = match self.cx.ty.kind(a.ty) {
                _ if self.is_handle(a.ty) => HELD_HANDLE,
                TyKind::Ptr(_) => HELD_PTR_FN,
                _ => HELD_PTR_OR_NULL,
            };
            let Some(Item::Def(f)) = self.cx.std_def(make) else {
                self.cx
                    .err("ICE: velt/ffi's held pointers are not loaded", a.span);
                return None;
            };
            let kind = H::Call {
                callee: Callee::Def(f, vec![t]),
                args: vec![a.clone()],
            };
            out.push(self.mk(kind, p, a.span));
        }
        Some((v, out))
    }

    /// Reports a handle passed at `at` to an async C function for a pointer parameter whose type
    /// is written another way than `Ptr<T>` (through an alias), which its call can't hold.
    fn aliased_handle_param(&mut self, at: velt_common::Span) {
        self.cx.error(
            Diagnostic::error("an async C function takes a `NativeHandle<T>` only for a parameter written `Ptr<T>` or `Ptr<T> | null`", at)
                .with_note("this parameter's type is written another way (through an alias): write it `Ptr<T>` in the declaration, so the call holds the handle until C is done"),
        );
    }

    /// Is `t` a `NativeHandle<T>` (what `native_handle_arg` leaves a handle argument as)?
    fn is_handle(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _) if self.cx.adt(*d).is_some_and(|a| a.qual_name == NATIVE_HANDLE))
    }

    /// The `NativeHandle<T>` that `t` is or extends, and its `T`.
    fn handle_of(&mut self, t: TyId) -> Option<(TyId, TyId)> {
        let mut cur = t;
        for _ in 0..64 {
            if let TyKind::Adt(d, args) = self.cx.ty.kind(cur) {
                if self
                    .cx
                    .adt(*d)
                    .is_some_and(|a| a.qual_name == NATIVE_HANDLE)
                {
                    return args.first().map(|held| (cur, *held));
                }
            }
            cur = self.cx.base_of(cur)?;
        }
        None
    }
}
