//! What an async function returns: a promise is adopted, each branch of a conditional is a return
//! of its own, a plain value is returned at once.

use velt_syntax::ast;

use super::ternary::returned_cond;
use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The value `e` returned from an async function whose result type is `ret` (not itself a
    /// promise): a promise (`return Promise.resolve(x)`, `return fetchIt()`) or a union holding
    /// one (`return fn()` with `fn: () => T | Promise<T>`) is adopted, as in JS (issue #1148).
    /// JS settles the function's promise as the returned one only after every enclosing scope
    /// is left (`finally` blocks, `using` disposal, closing the iterator of a `for…of`), and
    /// one microtask later than `return await` would. So the promise is stored and the scopes
    /// are left (a `break` out of the loop `wrap_adopted` puts around the body); after it the
    /// function takes one step and returns the awaited promise. A plain value of a union is
    /// returned at once, as `return 5` adds no steps in JS.
    pub(crate) fn async_returned(&mut self, e: &ast::Expr, ret: TyId) -> hir::Expr {
        let cleared = self.cleared_operand(e, ret == self.cx.ty.unit);
        let cond = returned_cond(e);
        let outer = std::mem::replace(&mut self.returned_cond, cond.map(|(at, _)| (at, ret)));
        let exp = self.returned_hint(e, ret);
        let h = match cleared {
            Some(x) => self.as_is_expr(x, Some(ret), Want::Move),
            None => self.expr(e, Some(exp), Want::Move),
        };
        self.returned_cond = outer;
        if cond.is_some() {
            // The `return` stays one: a branch may give a value.
            self.f.adopt_stmt = false;
            if h.ty == self.cx.ty.never {
                return h;
            }
        }
        // Its branches adopted their promises.
        if cond.is_some_and(|(_, whole)| whole) {
            return self.coerce(h, ret);
        }
        // An integer that a callback of the standard library returns (`returned`).
        if self.f.int_returns_number && self.cx.ty.is_int(h.ty) {
            return self.int_to_float(h, ret);
        }
        let span = h.span;
        // The promise is awaited after the enclosing `try` statements are left: what it
        // rejects with is thrown from the function, not into their `catch` blocks.
        let tries = std::mem::take(&mut self.f.tries);
        let dynamic =
            |s: &Self, t: TyId| matches!(s.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Unknown));
        let h = match self.cx.ty.kind(h.ty) {
            TyKind::Promise(..) => {
                self.await_throws(&h);
                self.f.adopt_stmt = true;
                Ok(self.adopt(h, ret, span))
            }
            // An `any` or `unknown` may hold a promise (#924), adopted; into a typed result,
            // its value (or the value it holds) converts with a check (`adopt_dynamic`).
            _ if dynamic(self, h.ty) && self.adopts_dynamic(ret) => {
                Ok(self.adopt_dynamic(h, ret, span))
            }
            _ => {
                self.await_union_with(h, false, span, &mut |s, read, _| s.adopt(read, ret, span))
                    .or_else(|h| {
                        let ty = h.ty;
                        match awaited(e) {
                            // What an `await` gave is no promise.
                            true => Err(h),
                            false => {
                                self.param_awaited(h, &mut |s, p| s.return_held(p, (ty, ret), span))
                            }
                        }
                    })
            }
        };
        self.f.tries = tries;
        match h {
            Ok(h) if h.ty == self.cx.ty.never => h,
            Ok(h) | Err(h) => match cleared {
                Some(x) => self.cleared_return(h, x, ret),
                None => self.coerce(h, ret),
            },
        }
    }

    /// `h`, a union with a promise member or a promise that may be missing, returned from an
    /// async body whose inferred result is `ret` (`awaited_union`): as with a written result
    /// ([`Self::async_returned`]).
    pub(crate) fn inferred_union_return(&mut self, h: hir::Expr, ret: TyId) -> hir::Expr {
        let span = h.span;
        let tries = std::mem::take(&mut self.f.tries);
        let h = self.await_union_with(h, false, span, &mut |s, read, _| {
            s.adopt_as(read, ret, true, span)
        });
        self.f.tries = tries;
        match h {
            Ok(h) if h.ty == self.cx.ty.never => h,
            Ok(h) | Err(h) if ret == self.cx.ty.unit => self.dropped_value(h),
            Ok(h) | Err(h) => self.coerce(h, ret),
        }
    }
}

/// Is `e` an `await`, possibly parenthesized?
fn awaited(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Await(_) => true,
        ast::ExprKind::Paren(inner) => awaited(inner),
        _ => false,
    }
}
