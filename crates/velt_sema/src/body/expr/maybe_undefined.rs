//! Tests of an array value that may be the `undefined` box of a field a constructor left unset
//! (#4320). Such a value is an array to the type checker, so `typeof`, `=== undefined`,
//! `== null`, truthiness, `??`, `||`, `&&` and `Array.isArray` fold to an array's answer. Where
//! the value is a path (read again for the test without running code), the fold becomes
//! `mayBeUndefined(xs) ? <undefined's answer> : <the fold>`. Lowering makes the test a compare
//! with the box where the array type may hold it, and lowers only the fold elsewhere (velt_vir
//! undefined_array.rs): a program without such a field gets the code it got before.

use velt_common::Span;

use super::truthiness::Test;
use crate::any::Dynamic;
use crate::body::places::{is_path, is_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// `mayBeUndefined(s)` where `s` is a path of an array or a union (or a member of one), which the test reads again.
    pub(crate) fn maybe_undefined_test(&mut self, s: &hir::Expr, span: Span) -> Option<hir::Expr> {
        // Also a member flow narrowing took out of a union, which `undefined` is not told from by
        // the tests of the others (`typeof x.u === "string" ? … : x.u instanceof Box`).
        let held = match &s.kind {
            H::UnwrapVariant { expr, .. } => self.object_union(expr.ty),
            _ => matches!(self.cx.ty.kind(s.ty), TyKind::Array(_)) || self.object_union(s.ty),
        };
        if !held || !tested_path(s) {
            return None;
        }
        let mut held = s.clone();
        set_place_mode(&mut held, hir::UseMode::Borrow);
        let b = self.cx.ty.bool_;
        Some(self.intrinsic(hir::Intrinsic::MayBeUndefined, vec![held], b, span))
    }

    /// Can the `undefined` of an unset field be converted to type `t`, as a union that holds it is
    /// ([`Self::undefined_converted`])? To an `any`, an `unknown`, another union, `T | undefined`,
    /// and to a primitive type, whose falsy value no test tells from it (`x instanceof Box ? "" :
    /// x` is a `string`). Not to an object type.
    fn converts_undefined(&mut self, t: TyId) -> bool {
        match self.cx.dynamic(t) {
            Some(d) => matches!(d, Dynamic::Any | Dynamic::Unknown),
            None => match self.cx.ty.kind(t) {
                TyKind::Str | TyKind::Float(_) | TyKind::Int(_) | TyKind::Bool => true,
                TyKind::Option(_, n) => n.has_undefined(),
                _ => self.cx.union_def(t).is_some(),
            },
        }
    }

    /// The match `e`, which converts each member of a union to `e`'s type, with an arm for
    /// `undefined` ([`Self::undefined_arm`]). Its body is a value of type `never`: to every pass
    /// here nothing reaches it, and lowering makes the value of the type there (velt_vir
    /// undefined_union.rs `converted_undefined`).
    pub(super) fn undefined_converted(&mut self, e: hir::Expr) -> hir::Expr {
        if !self.converts_undefined(e.ty) {
            return e;
        }
        let span = e.span;
        self.undefined_arm(e, |s| s.mk(H::Lit(hir::Lit::Unit), s.cx.ty.never, span))
    }

    /// `s === undefined` (`answer` where it is) of the union `s`, whose type has no nothing: a
    /// match whose one test is for the `undefined` of an unset field.
    pub(super) fn undefined_union_test(
        &mut self,
        s: hir::Expr,
        answer: bool,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.object_union(s.ty) {
            return Err(s);
        }
        let b = self.cx.ty.bool_;
        let lit = |cx: &Self, x| cx.mk(H::Lit(hir::Lit::Bool(x)), b, span);
        let rest = hir::Arm {
            pat: self.pat(hir::PatKind::Wildcard, s.ty, span),
            guard: None,
            body: lit(self, !answer),
        };
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms: vec![rest],
        };
        let test = self.mk(kind, b, span);
        Ok(self.undefined_arm(test, |cx| lit(cx, answer)))
    }

    /// The match `e` over the members of a union with an arm for the `undefined` of an unset field
    /// (#4191), `body`: a wildcard of type `never`, which only that value takes. Lowering leaves
    /// the arm out where the union never holds it (velt_vir undefined_union.rs). `e` itself for
    /// a union without such a value, or no match.
    pub(crate) fn undefined_arm(
        &mut self,
        mut e: hir::Expr,
        body: impl FnOnce(&mut Self) -> hir::Expr,
    ) -> hir::Expr {
        let H::Match { scrutinee, arms } = &mut e.kind else {
            return e;
        };
        let union = self.cx.ty.core(scrutinee.ty).unwrap_or(scrutinee.ty);
        if !self.object_union(union) {
            return e;
        }
        let pat = self.pat(hir::PatKind::Wildcard, self.cx.ty.never, e.span);
        let body = body(self);
        // Before the arm that takes every value flow narrowing ruled out.
        let wild = |a: &hir::Arm| matches!(a.pat.kind, hir::PatKind::Wildcard);
        let at = arms.iter().position(wild).unwrap_or(arms.len());
        let guard = None;
        arms.insert(at, hir::Arm { pat, guard, body });
        e
    }

    /// Is `t` a union with a member that is no primitive: one an unset field may hold as
    /// `undefined` (velt_vir undefined_union.rs, #4191)?
    fn object_union(&mut self, t: TyId) -> bool {
        (self.cx.union_members(t)).is_some_and(|ms| ms.into_iter().any(|m| !self.primitive_ty(m)))
    }

    /// `mayBeUndefined(s) ? if_undefined : fold` where `s` is an array path, else `fold`. Also
    /// `fold` where `if_undefined` moves a variable: the fold, which leaves it out, keeps it.
    pub(super) fn or_if_undefined(
        &mut self,
        s: &hir::Expr,
        if_undefined: impl FnOnce(&mut Self) -> hir::Expr,
        fold: hir::Expr,
    ) -> hir::Expr {
        let span = fold.span;
        let Some(test) = self.maybe_undefined_test(s, span) else {
            return fold;
        };
        let then = if_undefined(self);
        let then = self.shared_path(then);
        if moves_local(&then) {
            return fold;
        }
        let ty = fold.ty;
        let kind = H::If {
            cond: Box::new(test),
            then: Box::new(then),
            els: Box::new(fold),
        };
        self.mk(kind, ty, span)
    }

    /// `unset ? true : mayBeUndefined(s)` where `s` is an array path, else `unset`: a field test
    /// (`fieldLeftUnset(x.f)`, unset_tests.rs) that also holds where the field holds another
    /// object's `undefined` box (`k.b` of `new K(x.f)`).
    pub(super) fn or_undefined_test(&mut self, unset: hir::Expr, s: &hir::Expr) -> hir::Expr {
        let span = unset.span;
        let Some(test) = self.maybe_undefined_test(s, span) else {
            return unset;
        };
        let b = self.cx.ty.bool_;
        let yes = self.mk(H::Lit(hir::Lit::Bool(true)), b, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(yes),
            els: Box::new(test),
        };
        self.mk(kind, b, span)
    }

    /// A path the undefined branch takes over (`a ?? m`, `a || m`), as another reference to its
    /// value (`Intrinsic::Share`, as JavaScript shares it): moved, it couldn't be used again.
    fn shared_path(&mut self, mut e: hir::Expr) -> hir::Expr {
        let moved = matches!(e.kind, H::Local(_, hir::UseMode::Move) | H::Field { .. })
            && is_path(&e)
            && self.cx.is_shared_value(e.ty);
        if !moved {
            return e;
        }
        set_place_mode(&mut e, hir::UseMode::Borrow);
        let (ty, span) = (e.ty, e.span);
        self.intrinsic(hir::Intrinsic::Share, vec![e], ty, span)
    }

    /// The truthiness of an object `h` (`true`, `h` evaluated for its effects), `false` where it
    /// is the `undefined` box.
    pub(super) fn object_truthy(&mut self, h: hir::Expr) -> hir::Expr {
        let held = h.clone();
        let fold = self.then_const(h, true);
        self.bool_if_undefined(&held, false, fold)
    }

    /// Is every value of type `t` truthy: an object, an array, a function, a literal other than
    /// `0`, `""` and `false`?
    pub(crate) fn always_truthy(&mut self, t: TyId) -> bool {
        matches!(self.test_of(t), Test::Object | Test::Const(true))
    }

    /// `l || r` on an object, which is always truthy: `l`, used as `want`, or `r` (of `l`'s type)
    /// where `l` is the `undefined` box or a view of a nothing (`null!`).
    pub(super) fn object_or(
        &mut self,
        mut l: hir::Expr,
        r: hir::Expr,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if r.ty == l.ty && self.uses_proxy() && self.may_hold_nothing(l.ty) {
            return self.nothing_default(l, r, span);
        }
        match want {
            Want::Move => self.force_move(&mut l),
            Want::BorrowMut if is_place(&l) => set_place_mode(&mut l, UseMode::BorrowMut),
            Want::Borrow | Want::BorrowMut => {}
        }
        if r.ty != l.ty {
            return l;
        }
        let held = l.clone();
        self.or_if_undefined(&held, |_| r, l)
    }

    /// `l && r` where either may be a view of a nothing (`null!`): `null` at `r`'s type where `l`
    /// is one, else `r`.
    fn nothing_and(&mut self, mut l: hir::Expr, r: hir::Expr, any: TyId) -> hir::Expr {
        let (span, b) = (l.span.to(r.span), self.cx.ty.bool_);
        let mut stmts = vec![];
        if is_place(&l) {
            set_place_mode(&mut l, UseMode::Borrow);
        } else {
            self.force_move(&mut l);
            let (ty, at) = (l.ty, l.span);
            let t = self.new_local("<operand>", ty, false, at, LocalKind::Temp);
            let kind = hir::StmtKind::Let {
                local: t,
                init: Some(l),
            };
            stmts.push(hir::Stmt { kind, span: at });
            l = self.mk(H::Local(t, UseMode::Borrow), ty, at);
        }
        let ty = r.ty;
        let null = self.dynamic_nothing(hir::Nothing::Null, any, span);
        let kind = H::If {
            cond: Box::new(self.intrinsic(hir::Intrinsic::IsNullish, vec![l], b, span)),
            then: Box::new(self.intrinsic(hir::Intrinsic::AnyTo, vec![null], ty, span)),
            els: Box::new(r),
        };
        let e = self.mk(kind, ty, span);
        self.with_temps_value(stmts, e)
    }

    /// `l && r` on an object: `r` after `l`, or `l` itself (of `r`'s type) where it is the
    /// `undefined` box.
    pub(super) fn object_and(&mut self, l: hir::Expr, r: hir::Expr) -> hir::Expr {
        if self.uses_proxy() && self.may_hold_nothing(l.ty) && self.may_hold_nothing(r.ty) {
            if let Some(any) = self.any_ty() {
                return self.nothing_and(l, r, any);
            }
        }
        let (held, same) = (l.clone(), r.ty == l.ty);
        let fold = self.after_effects(l, r);
        if !same {
            return fold;
        }
        self.or_if_undefined(&held, |cx| cx.shared_copy(&held), fold)
    }

    /// Another reference to the value of path `s` (`Intrinsic::Share` of it, borrowed), which
    /// stays its owner's: `a && b` gives `a` where it is the `undefined` box.
    pub(super) fn shared_copy(&mut self, s: &hir::Expr) -> hir::Expr {
        let mut e = s.clone();
        set_place_mode(&mut e, hir::UseMode::Borrow);
        let (ty, span) = (e.ty, e.span);
        self.intrinsic(hir::Intrinsic::Share, vec![e], ty, span)
    }

    /// `or_if_undefined` with a `bool` constant for `undefined`'s answer.
    pub(super) fn bool_if_undefined(
        &mut self,
        s: &hir::Expr,
        b: bool,
        fold: hir::Expr,
    ) -> hir::Expr {
        let (ty, span) = (self.cx.ty.bool_, fold.span);
        self.or_if_undefined(s, |cx| cx.mk(H::Lit(hir::Lit::Bool(b)), ty, span), fold)
    }
}

/// A path the test reads again: a variable and its fields, also through a value that flow
/// narrowing unwrapped (`o.inner.f` after `o.inner !== null`), which reading again runs no code.
fn tested_path(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Local(..) | H::Global(_) => true,
        H::Field { base, .. } | H::UnwrapSome(base, _) | H::Downcast(base) => tested_path(base),
        H::UnwrapVariant { expr: base, .. } => tested_path(base),
        _ => false,
    }
}

/// Does `e` move a variable (a `Move` use of a local)?
fn moves_local(e: &hir::Expr) -> bool {
    matches!(e.kind, H::Local(_, hir::UseMode::Move))
        || crate::ctor_reads::children(e).into_iter().any(moves_local)
}
