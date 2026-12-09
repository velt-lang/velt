//! Tests that read a field a constructor may leave unset (#4298) as `undefined` where it is:
//! `typeof x.f === tag` and `x.f ?? d` on a field read whose type holds a pointer (an array, a
//! tuple, an object type, a promise, a symbol). They test `fieldLeftUnset(x.f)` first, which
//! lowering makes `false` and nothing more for a field that is always set, and read the value
//! only where it is set.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::{is_path, is_place, set_place_mode};
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// `fieldLeftUnset(s)`, where `s` reads a field (a place) whose type holds a pointer that a
    /// constructor letting `this` escape may leave null.
    pub(super) fn left_unset_test(&mut self, s: &hir::Expr, span: Span) -> Option<hir::Expr> {
        // A test this file made (`x.f ?? x.f`, at any depth: `x.f ?? x.f ?? x.f`) or a user
        // condition bound once (`unset_nullish`): unset where the branch it takes is.
        if let H::If { cond, then, els } = &s.kind {
            let (t, e) = match made_test(cond) {
                true => (
                    self.left_unset_test(then, span),
                    self.left_unset_test(els, span),
                ),
                false => (None, None),
            };
            if t.is_none() && e.is_none() {
                return None;
            }
            let b = self.cx.ty.bool_;
            let no = |cx: &mut Self| cx.mk(H::Lit(hir::Lit::Bool(false)), b, span);
            let t = t.unwrap_or_else(|| no(self));
            let e = e.unwrap_or_else(|| no(self));
            let kind = H::If {
                cond: cond.clone(),
                then: Box::new(t),
                els: Box::new(e),
            };
            return Some(self.mk(kind, b, span));
        }
        let b = self.cx.ty.bool_;
        (self.pointer_field(s))
            .then(|| self.intrinsic(hir::Intrinsic::FieldLeftUnset, vec![s.clone()], b, span))
    }

    /// Is `s` a field read (a place) whose type holds a pointer that a constructor letting `this`
    /// escape may leave null?
    fn pointer_field(&self, s: &hir::Expr) -> bool {
        if !matches!(s.kind, H::Field { .. }) || !is_place(s) {
            return false;
        }
        match self.cx.ty.kind(s.ty) {
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Promise(..) | TyKind::Symbol => true,
            TyKind::Adt(..) => self.cx.class_of(s.ty).is_none(),
            _ => false,
        }
    }

    /// Does `s` hold, where its value is, a user `?:` or a value bound once that reads such a
    /// field: something `?? d` binds (`unset_nullish`) rather than tests?
    fn needs_binding(&self, s: &hir::Expr) -> bool {
        match &s.kind {
            H::If { cond, then, els } if made_test(cond) => {
                self.needs_binding(then) || self.needs_binding(els)
            }
            H::If { .. } | H::Match { .. } => self.unset_inside(s),
            _ => false,
        }
    }

    /// Does `s` read such a field where its value is: the field itself, a branch of a `?:`, or the
    /// body of a value bound once (`unset_nullish`)?
    fn unset_inside(&self, s: &hir::Expr) -> bool {
        match &s.kind {
            H::If { then, els, .. } => self.unset_inside(then) || self.unset_inside(els),
            H::Match { arms, .. } => one_binding(arms).is_some_and(|a| self.unset_inside(&a.body)),
            _ => self.pointer_field(s),
        }
    }

    /// `typeof s` of the checked operand `s` (type_tests.rs `typeof_value`). A field of an inline
    /// object or tuple type (`{ a: Sq }`), which a constructor may leave unset with a null pointer
    /// in it, is `"undefined"` where it is unset (`fieldLeftUnset`), its value read only where it
    /// is set.
    pub(super) fn unset_typeof(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let inline = matches!(self.cx.ty.kind(s.ty), TyKind::Tuple(_))
            || (matches!(self.cx.ty.kind(s.ty), TyKind::Adt(..))
                && self.cx.class_of(s.ty).is_none());
        let unset = inline.then(|| self.left_unset_test(&s, span)).flatten();
        let Some(unset) = unset else {
            return self.typeof_of(s, span);
        };
        let str_ = self.cx.ty.str_;
        let undefined = self.str_lit("undefined", span);
        let rest = self.typeof_of(s, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(undefined),
            els: Box::new(rest),
        };
        self.mk(kind, str_, span)
    }

    /// `typeof e === tag` (`negate`: `!==`). On an unset field (`left_unset_test`) the answer
    /// is the one for `undefined`, and the value is not read.
    pub(crate) fn typeof_test(
        &mut self,
        operand: &ast::Expr,
        tag: &str,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.global_typeof_test(operand, tag, negate, span) {
            return h;
        }
        let s = self.type_test_operand(operand);
        let s = self.param_as_any(s);
        let Some(unset) = self.left_unset_test(&s, span) else {
            return self.typeof_test_of(s, tag, negate, span);
        };
        let b = self.cx.ty.bool_;
        let then = self.mk(
            H::Lit(hir::Lit::Bool((tag == "undefined") != negate)),
            b,
            span,
        );
        let els = self.typeof_test_of(s, tag, negate, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, b, span)
    }

    /// `s ?? d` on a field read `s` whose type has no `null` (never_null.rs): `d` where the field
    /// is unset, else `s`.
    pub(super) fn unset_nullish(&mut self, s: hir::Expr, d: hir::Expr, span: Span) -> hir::Expr {
        if !self.unset_inside(&s) {
            return s;
        }
        let ty = s.ty;
        // `x.f ?? (c ? x.f : y) ?? d`: a branch of a made test holds a value `?? d` must bind
        // (`needs_binding`), which a test can't see through without running `c` again. `?? d`
        // goes into both branches, where only one runs; `d` is copied, so only one that defines
        // no function and assigns nothing (`copyable`).
        let pushed = match &s.kind {
            H::If { cond, then, els } => {
                made_test(cond)
                    && (self.needs_binding(then) || self.needs_binding(els))
                    && copyable(&d)
            }
            _ => false,
        };
        if pushed {
            let H::If { cond, then, els } = s.kind else {
                unreachable!()
            };
            let then = Box::new(self.unset_nullish(*then, d.clone(), span));
            let els = Box::new(self.unset_nullish(*els, d, span));
            return self.mk(H::If { cond, then, els }, ty, span);
        }
        let user_if = matches!(&s.kind, H::If { cond, .. } if !made_test(cond));
        let bound = matches!(&s.kind, H::Match { arms, .. } if one_binding(arms).is_some());
        // `(c ? x.f : y) ?? d`: `c` bound once, then `?? d` on the `?:` of the bound value, whose
        // branches are tested under it (`made_test`), with `d` checked once.
        if user_if {
            let H::If { cond, then, els } = s.kind else {
                unreachable!()
            };
            let b = self.cx.ty.bool_;
            let (l, mode) = self.option_binding(&cond, b, "<unset-cond>", true);
            let at = cond.span;
            let local = self.mk(H::Local(l, mode), b, at);
            let kind = H::If {
                cond: Box::new(local),
                then,
                els,
            };
            let inner = self.mk(kind, ty, span);
            let body = self.unset_nullish(inner, d, span);
            let rty = body.ty;
            let arms = vec![hir::Arm {
                pat: self.pat(hir::PatKind::Binding(l, mode), b, at),
                guard: None,
                body,
            }];
            let kind = H::Match {
                scrutinee: cond,
                arms,
            };
            return self.mk(kind, rty, span);
        }
        // `?? d` on a value bound once (an inner level of the above): `d` goes inside, where the
        // bound value is.
        if bound {
            let H::Match { scrutinee, arms } = s.kind else {
                unreachable!()
            };
            let mut arms = arms;
            let arm = arms.pop().expect("one arm");
            let body = self.unset_nullish(arm.body, d, span);
            let rty = body.ty;
            let arms = vec![hir::Arm { body, ..arm }];
            return self.mk(H::Match { scrutinee, arms }, rty, span);
        }
        let Some(unset) = self.left_unset_test(&s, span) else {
            return s;
        };
        let ty = s.ty;
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(d),
            els: Box::new(s),
        };
        self.mk(kind, ty, span)
    }

    /// `s ?? rhs` on an object-type field, which may hold a nothing (never_null.rs
    /// `param_nullish`) and whose binding counts its parts before the test: where the field may
    /// be left unset, `rhs`, as Node gives. One that defines no function (`simple_default`) is
    /// checked again for that branch: `fieldLeftUnset(s) ? rhs : (s ?? rhs)`, a test the next
    /// `??` of a chain sees through. Any other is checked once (`unset_once_nullish`).
    pub(super) fn unset_param_nullish(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let unset = self.left_unset_test(&s, span);
        if unset.is_some() && !simple_default(rhs) {
            return self.unset_once_nullish(s, rhs, span);
        }
        let reported = self.cx.diags.len();
        let rest = self.param_nullish(s, rhs, span);
        let Some(unset) = unset.filter(|_| self.cx.diags.len() == reported) else {
            return rest;
        };
        let ty = rest.ty;
        let d = self.expr(rhs, Some(ty), Want::Move);
        let d = self.coerce(d, ty);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(d),
            els: Box::new(rest),
        };
        self.mk(kind, ty, span)
    }

    /// `s ?? rhs` on an object-type field that may be left unset, with `rhs` checked once: on a
    /// path, `unset_path_nullish`; on the field of a value that is not one (`getH(x).f`,
    /// `xs[i].f`), that value bound once first, `match getH(x) { b => b.f ?? rhs }`, so the call
    /// runs once.
    fn unset_once_nullish(&mut self, mut s: hir::Expr, rhs: &ast::Expr, span: Span) -> hir::Expr {
        let Some(slot) = non_path_base(&mut s) else {
            let unset = self
                .left_unset_test(&s, span)
                .expect("ICE: an unset field read");
            return self.unset_path_nullish(s, unset, rhs, span);
        };
        let (bty, at) = (slot.ty, slot.span);
        let consume = !is_place(slot);
        let (l, mode) = self.option_binding(slot, bty, "<unset-base>", consume);
        if mode == hir::UseMode::Move {
            self.force_move(slot);
        }
        let local = self.mk(H::Local(l, hir::UseMode::Borrow), bty, at);
        let base = std::mem::replace(slot, local);
        let unset = self
            .left_unset_test(&s, span)
            .expect("ICE: an unset field read");
        let body = self.unset_path_nullish(s, unset, rhs, span);
        let rty = body.ty;
        let arms = vec![hir::Arm {
            pat: self.pat(hir::PatKind::Binding(l, mode), bty, at),
            guard: None,
            body,
        }];
        let kind = H::Match {
            scrutinee: Box::new(base),
            arms,
        };
        self.mk(kind, rty, span)
    }

    /// `s ?? rhs` on an object-type field read through a path (`x.f`, `w.h.f`: no call), where
    /// `rhs` defines a function and is checked once: `(fieldLeftUnset(s) || s is a nothing) ?
    /// rhs : s`, as Node gives `rhs` for both. The test reads the path again, which runs no code,
    /// and borrows the value, so nothing is counted before the field is known to be set.
    fn unset_path_nullish(
        &mut self,
        s: hir::Expr,
        unset: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (ty, b) = (s.ty, self.cx.ty.bool_);
        let d = self.expr(rhs, Some(ty), Want::Move);
        let mut held = s.clone();
        set_place_mode(&mut held, hir::UseMode::Borrow);
        let nothing = self.intrinsic(hir::Intrinsic::IsNullish, vec![held], b, span);
        let yes = self.mk(H::Lit(hir::Lit::Bool(true)), b, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(yes),
            els: Box::new(nothing),
        };
        let cond = self.mk(kind, b, span);
        let mut v = s;
        let mode = self.use_mode(ty, Want::Move);
        set_place_mode(&mut v, mode);
        let (v, d, rty) = self.nullish_join(v, d, ty, None);
        if rty == self.cx.ty.error {
            return self.error_expr(span);
        }
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(d),
            els: Box::new(v),
        };
        self.mk(kind, rty, span)
    }
}

/// Is `c` a condition this file's tests are made of: `fieldLeftUnset`, a `bool` literal, a local
/// (a user condition bound once, `unset_nullish`), or a `?:` of these? None of them runs code,
/// so a test of the branches an `If` on `c` takes may evaluate `c` again.
fn made_test(c: &hir::Expr) -> bool {
    match &c.kind {
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldLeftUnset),
            ..
        } => true,
        H::Lit(hir::Lit::Bool(_)) | H::Local(..) => true,
        H::If { cond, then, els } => made_test(cond) && made_test(then) && made_test(els),
        _ => false,
    }
}

/// May the checked `e` be copied into another branch: does it define no function, assign
/// nothing, and hold no block, `match`, `await` or `throw`?
fn copyable(e: &hir::Expr) -> bool {
    let leaf = !matches!(
        e.kind,
        H::Closure(_)
            | H::Block(_)
            | H::Match { .. }
            | H::Assign { .. }
            | H::CompoundAssign { .. }
            | H::Await(_)
            | H::Throw(_)
    );
    leaf && crate::ctor_reads::children(e).into_iter().all(copyable)
}

/// The one arm of a `match` that binds its scrutinee to a name, unguarded: a value bound once.
fn one_binding(arms: &[hir::Arm]) -> Option<&hir::Arm> {
    match arms {
        [a] if a.guard.is_none() && matches!(a.pat.kind, hir::PatKind::Binding(..)) => Some(a),
        _ => None,
    }
}

/// The base of the field read `e` (`f(x)` of `f(x).g.f`) that is not a path, if any.
fn non_path_base(e: &mut hir::Expr) -> Option<&mut hir::Expr> {
    let H::Field { base, .. } = &mut e.kind else {
        return None;
    };
    if is_path(base) {
        return None;
    }
    if matches!(base.kind, H::Field { .. }) {
        return non_path_base(base);
    }
    Some(base)
}

/// Whether `e` can be checked a second time, for another branch: an expression that defines
/// no function (an arrow, a function expression, an object literal's method) and assigns
/// nothing, made of the kinds below, checked once without a diagnostic.
fn simple_default(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    let all = |xs: &[ast::Expr]| xs.iter().all(simple_default);
    match &e.kind {
        E::Lit(_) | E::Ident(_) | E::This | E::NumArray(_) => true,
        E::Paren(x) | E::Unary { expr: x, .. } | E::Cast { expr: x, .. } => simple_default(x),
        E::NonNull(x) | E::Await(x) | E::Spread(x) => simple_default(x),
        E::Member { object, .. } => simple_default(object),
        E::Index {
            object,
            index,
            more,
            ..
        } => simple_default(object) && simple_default(index) && all(more),
        E::Binary { lhs, rhs, .. } => simple_default(lhs) && simple_default(rhs),
        E::Cond { cond, then, els } => {
            simple_default(cond) && simple_default(then) && simple_default(els)
        }
        E::Call { callee, args, .. } => simple_default(callee) && all(args),
        E::Template { exprs: xs, .. } | E::Array(xs) | E::New { args: xs, .. } => all(xs),
        E::Object(ps) => ps.iter().all(|p| match p {
            ast::ObjectProp::KeyValue(_, v) | ast::ObjectProp::Spread(v) => simple_default(v),
            ast::ObjectProp::Shorthand(_) => true,
            ast::ObjectProp::Method(_) => false,
        }),
        _ => false,
    }
}
