//! A `NativeHandle<T>` passed for a C function's `Ptr<T>` parameter (#2187 step 6,
//! docs/internals/design/c-ffi.md "Native objects"): the argument stays the handle, and lowering
//! enters it for the call and leaves it after (velt_vir `lower/c_call.rs`), so the object it holds
//! is never released under the call. Entering a closed handle throws `HandleClosed`, which the
//! call may now throw.
//!
//! Only the argument itself converts ([`FnCx::c_handle_arg`], by its span), and only where it
//! would otherwise be a type error, so every other argument is checked as before.

use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::ThrowSrc;
use crate::hir::{self, TyId, TyKind};

/// std's `NativeHandle` (std/ffi/native_handle.velt).
const NATIVE_HANDLE: &str = velt_common::std_item!(ffi_native_handle, "NativeHandle");
/// std's `HandleClosed` (std/ffi/handle_closed.velt).
const HANDLE_CLOSED: &str = velt_common::std_item!(ffi_handle_closed, "HandleClosed");

impl FnCx<'_, '_> {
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

    /// `h`, a `NativeHandle<T>` passed as the argument being checked for a C function's `Ptr<T>`
    /// parameter (`exp`), as it is; `Err(h)` for any other value or place.
    pub(super) fn native_handle_arg(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.c_handle_arg != Some(h.span) {
            return Err(h);
        }
        let (Some(pointee), Some(held)) = (self.c_pointee(exp), self.handle_pointee(h.ty)) else {
            return Err(h);
        };
        if held != pointee {
            return Err(h);
        }
        if let Some(Item::Def(d)) = self.cx.std_def(HANDLE_CLOSED) {
            let closed = self.cx.ty.intern(TyKind::Adt(d, vec![]));
            self.throw_src(ThrowSrc::Direct(closed, h.span));
        }
        Ok(h)
    }

    /// The `T` of `NativeHandle<T>`.
    fn handle_pointee(&self, t: TyId) -> Option<TyId> {
        let TyKind::Adt(d, args) = self.cx.ty.kind(t) else {
            return None;
        };
        let a = self.cx.adt(*d)?;
        (a.qual_name == NATIVE_HANDLE)
            .then(|| args.first().copied())
            .flatten()
    }
}
