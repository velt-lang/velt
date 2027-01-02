//! `v.store(xs, at)` and `v.storePartial(xs, at)` of SIMD (std/simd) into an array the program may have
//! frozen (#8511): std's methods write the array's memory, past the tests of an element's write, so the
//! call is tested as the write of the element it starts at is:
//! `if (IsFrozen(xs) && at < xs.length) <the error>; v.store(xs, at)`, once the arguments are evaluated.
//! A place outside the array is std's range error, and one at its end writes nothing.

use velt_common::Span;

use super::super::super::places::{is_path, set_place_mode};
use crate::body::FnCx;
use crate::hir::{self, BinOp, ExprKind as H, Intrinsic, TyId, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// `call` (checked) of the method `name` of a `recv` with that test, where it stores a vector into an
    /// array whose writes this round tests; `call` otherwise.
    pub(in crate::body::expr) fn frozen_vector_store(
        &mut self,
        recv: TyId,
        name: &str,
        mut call: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        if !matches!(name, "store" | "storePartial") || self.cx.scopes[self.module].is_std {
            return call;
        }
        // A 128-bit vector is a type of its own, a wide one a struct of std.
        let vector = match *self.cx.ty.kind(recv) {
            hir::TyKind::Simd(_) => true,
            hir::TyKind::Adt(d, _) => {
                (self.cx.adt(d)).is_some_and(|a| a.qual_name.starts_with("std/simd/"))
            }
            _ => false,
        };
        let H::Call { args, .. } = &mut call.kind else {
            return call;
        };
        let [v, xs, at] = args.as_mut_slice() else {
            return call;
        };
        if !vector || !self.cx.frozen_array_checked(xs.ty) {
            return call;
        }
        let mut lets = vec![];
        // Each evaluated once, in order, before the test: the vector may be made by code that freezes the
        // array or changes it. An array and a place that only read are read after it, by both.
        let simple = is_path(xs) && reads_only(at);
        let held = match simple {
            true if is_path(v) => vec![],
            true => vec![v],
            false => vec![v, &mut *xs, &mut *at],
        };
        for e in held {
            let value = self.share_if_place(e.clone());
            *e = self.temp("<stored>", value, &mut lets);
        }
        let (mut array, at) = (xs.clone(), at.clone());
        set_place_mode(&mut array, UseMode::Borrow);
        set_place_mode(xs, UseMode::BorrowMut);
        let test = self.frozen_vector_test(array, at, span);
        lets.push(hir::Stmt {
            kind: hir::StmtKind::Expr(test),
            span,
        });
        self.with_lets(lets, call)
    }

    /// `if (IsFrozen(array) && at < array.length) frozenArrayFail("set", array.length, at, …)`.
    fn frozen_vector_test(&mut self, array: hir::Expr, at: hir::Expr, span: Span) -> hir::Expr {
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        let (bool_, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
        let (f64_, never, usize) = (self.cx.ty.f64, self.cx.ty.never, self.cx.ty.usize);
        let frozen = self.intrinsic(Intrinsic::IsFrozen, vec![array.clone()], bool_, span);
        let len = self.intrinsic(Intrinsic::ArrayLen, vec![array], usize, span);
        let inside = H::Binary {
            op: BinOp::Lt,
            lhs: Box::new(at.clone()),
            rhs: Box::new(len.clone()),
        };
        let inside = self.mk(inside, bool_, span);
        let number = |s: &mut Self, h| ty::F64::of(s.mk(H::Cast(Box::new(h)), f64_, span));
        let (len, at) = (number(self, len), number(self, at));
        let float = |s: &mut Self, x| ty::F64::of(s.mk(H::Lit(hir::Lit::Float(x)), f64_, span));
        let (b, c, argc) = (
            float(self, f64::NAN),
            float(self, f64::NAN),
            float(self, 1.0),
        );
        let op = ty::Str::of(self.str_lit("set", span));
        let fail = hooks::frozen_array_fail(op, len, at, b, c, argc).emit_fault(self, never, span);
        let fail = self.coerce(fail, unit);
        let when = |s: &mut Self, cond, then| {
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(s.unit_expr(span)),
            };
            s.mk(kind, unit, span)
        };
        let refused = when(self, inside, fail);
        when(self, frozen, refused)
    }
}

/// Can `e`, a place in an array, be read twice, and before the array it follows: a number, a variable, or
/// one made of them?
fn reads_only(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Lit(_) => true,
        H::Cast(x) | H::Unary { expr: x, .. } => reads_only(x),
        H::Binary { lhs, rhs, .. } => reads_only(lhs) && reads_only(rhs),
        _ => is_path(e),
    }
}
