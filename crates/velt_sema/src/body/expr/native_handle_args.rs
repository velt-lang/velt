//! A `NativeHandle<T>` passed for a C function's `Ptr<T>` parameter (#2187 step 6,
//! docs/internals/design/c-ffi.md "Native objects"): the argument stays the handle, and lowering
//! enters it for the call and leaves it after (velt_vir `lower/c_call.rs`), so the object it holds
//! is never released under the call. Entering a closed handle throws `HandleClosed`, which the
//! call may now throw.
//!
//! Only the argument itself converts ([`FnCx::c_handle_arg`], by its span), and only where it
//! would otherwise be a type error, so every other argument is checked as before.

use velt_common::Diagnostic;

use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::ThrowSrc;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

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
        if here != Some((h.span, false)) || held != pointee {
            let (have, want) = (self.cx.display(h.ty), self.cx.display(exp));
            let why = match here {
                Some((_, false)) => {
                    format!("the handle's pointer is a `Ptr<{}>`", self.cx.display(held))
                }
                Some((_, true)) => "a call through a `CFunction` doesn't take a handle".to_string(),
                None => "here it is a value of its own, not a pointer".to_string(),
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
