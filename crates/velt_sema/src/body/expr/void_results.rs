//! A value giving nothing where a `T | void` is expected (#4964, #4965, #4986). Velt holds
//! `T | void` as `T | undefined`, with the union marked as written with `void`
//! (`Types::void_union`): as in TypeScript, such a result takes a `void` value, which gives
//! `undefined` there after it runs, as a block body falling off its end does. That covers an
//! arrow's expression body (`onClick={() => count.set(1)}` for `() => void | Promise<void>`),
//! `let x: T | void = f()` and `return f();` in a `T | void` function. A `() => void` value
//! stored into such a function type gets the adapter of any function value converted to another
//! function type (`adapt_fn`), an arrow calling it, which is the first case. A `T | undefined`
//! written without `void` takes no such value, as TypeScript refuses it (TS2322).

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// Does a result of type `t` take a `void` value as `undefined`: is it a `T | void`
    /// (`Types::void_union`), as TypeScript's `void` member of a union takes it?
    fn undefined_result(&self, t: TyId) -> bool {
        self.cx.ty.is_void_union(t)
    }

    /// `h` where `exp` is expected, when `h` gives nothing and `exp` is a `T | void`: `h` run,
    /// then `undefined` (`let x: T | void = f()`, `return f();` in a `T | void` function).
    pub(super) fn void_value_as_undefined(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        // `s[i]` past the end of a string is `undefined` too (str_index.rs).
        if self.missing_fits(&h, exp) {
            return self.missing_as(h, exp);
        }
        if exp == self.cx.ty.unit && h.ty == self.cx.ty.undefined() {
            return Ok(self.undefined_as_void(h));
        }
        // So is an element of `[]` (empty_element.rs).
        let h = match self.empty_element_as(h, exp) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        if h.ty != self.cx.ty.unit || !self.undefined_result(exp) {
            return Err(h);
        }
        let h = self.void_as_undefined(h);
        Ok(self.coerce(h, exp))
    }

    /// The expression body `e` of an arrow whose result is `ret`, when `ret` is a `T | void`
    /// and `e` gives nothing: `e` run, then `undefined` as `ret`. `None` otherwise (the body is
    /// returned as written).
    pub(super) fn void_body_as_undefined(&mut self, e: &ast::Expr, ret: TyId) -> Option<hir::Expr> {
        if !self.undefined_result(ret) || self.trial_type(e) != Some(self.cx.ty.unit) {
            return None;
        }
        let h = self.expr(e, None, super::Want::Move);
        let h = self.void_as_undefined(h);
        Some(self.coerce(h, ret))
    }

    /// `h` where `exp` is expected, `plain` being `(h's type, exp)` without their `T | void`s:
    /// `h` as its own type without them, converted to `exp`'s as such values are, then as `exp`.
    /// The two kinds of type are one once lowered, so only the middle conversion is code, the
    /// one a program writing `undefined` for `void` has.
    pub(super) fn coerce_without_voids(
        &mut self,
        h: hir::Expr,
        plain: (TyId, TyId),
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        let mut h = match plain.0 == h.ty {
            true => h,
            false => self.mk(hir::ExprKind::Upcast(Box::new(h)), plain.0, span),
        };
        if h.ty != plain.1 {
            h = self.try_coerce(h, plain.1)?;
        }
        Ok(match plain.1 == exp {
            true => h,
            false => self.mk(hir::ExprKind::Upcast(Box::new(h)), exp, span),
        })
    }
}
