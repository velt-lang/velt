//! Tests that read a field a constructor may leave unset (#4298) as `undefined` where it is:
//! `typeof x.f === tag` and `x.f ?? d` on a field read whose type holds a pointer (an array, a
//! tuple, an object type, a promise, a symbol). They test `fieldLeftUnset(x.f)` first, which
//! lowering makes `false` and nothing more for a field that is always set, and read the value
//! only where it is set.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::is_place;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// `fieldLeftUnset(s)`, where `s` reads a field (a place) whose type holds a pointer that a
    /// constructor letting `this` escape may leave null.
    pub(super) fn left_unset_test(&mut self, s: &hir::Expr, span: Span) -> Option<hir::Expr> {
        // A test this file made (`x.f ?? x.f`): unset where the branch it takes is.
        if let H::If { cond, then, els } = &s.kind {
            let made = matches!(
                &cond.kind,
                H::Call {
                    callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldLeftUnset),
                    ..
                }
            );
            let (t, e) = match made {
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
        if !matches!(s.kind, H::Field { .. }) || !is_place(s) {
            return None;
        }
        let pointer = match self.cx.ty.kind(s.ty) {
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Promise(..) | TyKind::Symbol => true,
            TyKind::Adt(..) => self.cx.class_of(s.ty).is_none(),
            _ => false,
        };
        let b = self.cx.ty.bool_;
        pointer.then(|| self.intrinsic(hir::Intrinsic::FieldLeftUnset, vec![s.clone()], b, span))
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
    /// be left unset, `fieldLeftUnset(s) ? rhs : (s ?? rhs)`, as Node gives `rhs` there. `rhs` is
    /// checked again for that branch, so only one that defines no function (`simple_default`).
    pub(super) fn unset_param_nullish(
        &mut self,
        lhs: &ast::Expr,
        s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let unset = self.left_unset_test(&s, span);
        let reported = self.cx.diags.len();
        let rest = self.param_nullish(s, rhs, span);
        let Some(unset) = unset.filter(|_| self.cx.diags.len() == reported) else {
            return rest;
        };
        let ty = rest.ty;
        let d = match simple_default(rhs) {
            true => {
                let d = self.expr(rhs, Some(ty), Want::Move);
                self.coerce(d, ty)
            }
            // A default checked once only: the read stops where the field is unset, as lowering
            // stops a read it can't pass on (velt_vir unset_reads.rs).
            false => {
                let name = path_text(lhs).unwrap_or_else(|| "(intermediate value)".into());
                let text = format!("TypeError: {name} is read before the constructor assigns it");
                let (str_, never) = (self.cx.ty.str_, self.cx.ty.never);
                let msg = self.mk(H::Lit(hir::Lit::Str(text)), str_, span);
                self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span)
            }
        };
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(d),
            els: Box::new(rest),
        };
        self.mk(kind, ty, span)
    }
}

/// The source text of a path (`x.f`, `this.a.b`), with a call's result as Node names it
/// (`(intermediate value).f`).
fn path_text(e: &ast::Expr) -> Option<String> {
    use ast::ExprKind as E;
    match &e.kind {
        E::Ident(i) => Some(i.name.clone()),
        E::This => Some("this".into()),
        E::Paren(x) | E::NonNull(x) => path_text(x),
        E::Member { object, prop, .. } => {
            let o = path_text(object).unwrap_or_else(|| "(intermediate value)".into());
            Some(format!("{o}.{}", prop.name))
        }
        _ => None,
    }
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
