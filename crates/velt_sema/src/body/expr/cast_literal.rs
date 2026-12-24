//! A field of a literal type read on an assertion, `(x as Circle).kind` with `kind: "circle"`
//! (#6393). `as` converts nothing in JavaScript, so the read gives what `x` holds, as in a type
//! guard's `(x as Circle).kind === "circle"`. A value of a literal type has no bits, so a read by
//! the asserted type would give the type's literal for any `x`.
//!
//! Where the value itself will do, the read has the type `any`: an operand of `===`, `!==`, `==`
//! or `!=`, a `switch`, a condition, a nullish or `typeof` test, and where an `any` or `unknown`
//! is expected. Anywhere else it is that value checked as the literal type: a `TypeError` for
//! another one. On a union with the asserted type as a member the value comes from a match
//! (`cast_member.rs`), or is the union's own discriminant where every member has one
//! ([`FnCx::asserted_discriminant`]); on anything else it comes through `any`.
//!
//! A read whose own type is the same literal type (`(c as Base).kind` of a `c: Circle`) keeps it:
//! nothing can differ, and a comparison folds.

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::cast_member::CastTest;
use super::object_builtins::strip_parens;
use super::type_tests::LitEq;
use crate::body::narrow::literal_of;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// The assertion a path of fields starts at (`(x as M).a.b`): what it asserts, its type, and the
/// fields after it.
struct Asserted<'a> {
    value: &'a ast::Expr,
    ty: &'a ast::TypeExpr,
    path: Vec<&'a str>,
}

fn asserted(object: &ast::Expr) -> Option<Asserted<'_>> {
    match &strip_parens(object).kind {
        ast::ExprKind::Cast { expr, ty } => Some(Asserted {
            value: expr,
            ty,
            path: vec![],
        }),
        ast::ExprKind::Member { object, prop, .. } => {
            let mut a = asserted(object)?;
            a.path.push(&prop.name);
            Some(a)
        }
        ast::ExprKind::NonNull(x) => asserted(x),
        _ => None,
    }
}

/// `object` with the assertion it starts at made one to `any`.
fn as_any(object: &mut ast::Expr) {
    match &mut object.kind {
        ast::ExprKind::Cast { ty, .. } => {
            ty.kind = ast::TypeExprKind::Named {
                path: vec![ast::Ident {
                    name: "any".into(),
                    span: ty.span,
                }],
                args: vec![],
            };
        }
        ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) => as_any(x),
        ast::ExprKind::Member { object, .. } => as_any(object),
        _ => {}
    }
}

/// The spans of `es` (parentheses stripped) that read a field of an assertion.
fn asserted_reads(es: &[&ast::Expr]) -> Vec<Span> {
    (es.iter().map(|e| strip_parens(e)))
        .filter(
            |e| matches!(&e.kind, ast::ExprKind::Member { object, .. } if asserted(object).is_some()),
        )
        .map(|e| e.span)
        .collect()
}

impl FnCx<'_, '_> {
    /// Marks the operands of a comparison: `==` (`eq`) compares what each side holds, also a
    /// narrowed one a call cleared, and an assertion's field as it is (module docs). The marks
    /// made before go back to [`Self::unmark_operands`].
    pub(super) fn mark_operands(
        &mut self,
        eq: bool,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
    ) -> (usize, usize) {
        let marks = (self.as_is_spans.len(), self.cast_literal_reads.len());
        if eq && self.has_breakable_narrowing() {
            self.mark_value(lhs, true);
            self.mark_value(rhs, true);
        }
        if eq {
            self.cast_literal_reads.extend(asserted_reads(&[lhs, rhs]));
        }
        marks
    }

    pub(super) fn unmark_operands(&mut self, (as_is, literals): (usize, usize)) {
        self.as_is_spans.truncate(as_is);
        self.cast_literal_reads.truncate(literals);
    }

    /// `lhs == rhs`, one of them a literal, where the other is such a read.
    pub(super) fn asserted_eq(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        negate: bool,
        span: Span,
    ) -> Option<LitEq> {
        let (lit_first, lit, read) = match (literal_of(lhs), literal_of(rhs)) {
            (Some(_), None) => (true, lhs, rhs),
            (None, Some(_)) => (false, rhs, lhs),
            _ => return None,
        };
        if let Some(own) = self.asserted_discriminant(read) {
            return match lit_first {
                true => self.literal_eq(lhs, &own, negate, span),
                false => self.literal_eq(&own, rhs, negate, span),
            };
        }
        let value = self.asserted_value(read)?;
        let lit = self.expr(lit, Some(value.ty), Want::Borrow);
        Some(match lit_first {
            true => LitEq::Operands(lit, value),
            false => LitEq::Operands(value, lit),
        })
    }

    /// `x.kind` for an `e` that is `(x as Circle).kind` of a union `x` whose every member has a
    /// `kind` of a literal type: the discriminant, which needs no `any`.
    pub(crate) fn asserted_discriminant(&mut self, e: &ast::Expr) -> Option<ast::Expr> {
        let e = strip_parens(e);
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &e.kind
        else {
            return None;
        };
        let ast::ExprKind::Cast { expr, .. } = &strip_parens(object).kind else {
            return None;
        };
        let from = self.peek_ty(expr)?;
        self.cx.union_def(from)?;
        for m in self.cx.union_members(from)? {
            let field = self.cx.member_field_ty(m, &prop.name)?;
            self.cx.lit_value(field)?;
        }
        let kind = ast::ExprKind::Member {
            object: expr.clone(),
            prop: prop.clone(),
            optional: false,
        };
        Some(synth(kind, e.span))
    }

    /// The value `e` reads, where it is such a read that is compared or switched on.
    pub(crate) fn asserted_value(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let e = strip_parens(e);
        let ast::ExprKind::Member {
            object,
            prop,
            optional,
        } = &e.kind
        else {
            return None;
        };
        let mark = self.cast_literal_reads.len();
        self.cast_literal_reads.push(e.span);
        let h = self.cast_literal_read((object, prop, *optional), None, Want::Borrow, e.span);
        self.cast_literal_reads.truncate(mark);
        h
    }

    /// `object.prop` (or `object?.prop`) where `object` is an assertion, or a path of fields on
    /// one, and `prop` of a literal type there (module docs); `None` for any other read.
    pub(super) fn cast_literal_read(
        &mut self,
        (object, prop, optional): (&ast::Expr, &ast::Ident, bool),
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut {
            return None;
        }
        let a = asserted(object)?;
        let mark = self.cx.diags.len();
        let target = self.resolve(a.ty);
        self.cx.diags.truncate(mark);
        let path: Vec<&str> = a.path.iter().copied().chain([&*prop.name]).collect();
        let field = self.path_type(target, &path)?;
        if !self.only_literals(field) {
            return None;
        }
        let mut value = strip_parens(a.value);
        while let ast::ExprKind::Cast { expr, .. } = &value.kind {
            value = strip_parens(expr);
        }
        let from = self.peek_ty(value);
        if from.is_some_and(|f| self.path_type(f, &path) == Some(field)) {
            return None;
        }
        let test = (self.cast_member_test).filter(|(s, _)| *s == span);
        let raw = exp.is_some_and(|t| self.cx.dynamic(t).is_some())
            || test.is_some_and(|(_, t)| t != CastTest::Number)
            || self.cast_literal_reads.contains(&span);
        let union = from.is_some_and(|f| {
            let f = self.cx.ty.core(f).unwrap_or(f);
            self.cx.union_def(f).is_some()
        });
        // The checked read of a union's member stops for another value by itself.
        let direct = a.path.is_empty() && union;
        if direct && !raw {
            return None;
        }
        let h = match direct {
            true => {
                let any = Some((span, CastTest::Any));
                let outer = std::mem::replace(&mut self.cast_member_test, any);
                let h = self.cast_member_read(object, prop, optional, want, span);
                self.cast_member_test = outer;
                h.filter(|h| self.cx.dynamic(h.ty).is_some())
            }
            false => None,
        };
        let h = match h {
            Some(h) => h,
            None => {
                let mut object = object.clone();
                as_any(&mut object);
                let kind = ast::ExprKind::Member {
                    object: Box::new(object),
                    prop: prop.clone(),
                    optional,
                };
                let read = synth(kind, span);
                self.expr(&read, None, Want::Borrow)
            }
        };
        if self.cx.diags.len() > mark {
            // No value an `any` can hold: read as before.
            self.cx.diags.truncate(mark);
            return None;
        }
        Some(match (raw, test) {
            (true, Some((_, CastTest::Truthy))) => self.truthy(h),
            (true, _) => h,
            (false, _) => {
                let t = match optional {
                    true => self.as_is_ty(field),
                    false => field,
                };
                self.cast_dynamic(h, t)
            }
        })
    }

    /// The type the fields `path` lead to from a value of type `t`: the one every member of a
    /// union has there.
    fn path_type(&mut self, t: TyId, path: &[&str]) -> Option<TyId> {
        let t = self.cx.ty.core(t).unwrap_or(t);
        let Some((name, rest)) = path.split_first() else {
            return Some(t);
        };
        let members = match self.cx.union_def(t) {
            Some(_) => self.cx.union_members(t)?,
            None => vec![t],
        };
        let mut found = None;
        for m in members {
            let f = self.cx.member_field_ty(m, name)?;
            let f = match rest.is_empty() {
                true => f,
                false => self.path_type(f, rest)?,
            };
            if found.is_some_and(|x| x != f) {
                return None;
            }
            found = Some(f);
        }
        found
    }

    /// Has type `t` (out of its `null` / `undefined`) only literal types?
    fn only_literals(&mut self, t: TyId) -> bool {
        let t = self.cx.ty.core(t).unwrap_or(t);
        match self.cx.union_def(t) {
            Some(_) => (self.cx.union_members(t).unwrap_or_default())
                .into_iter()
                .all(|m| self.cx.lit_value(m).is_some()),
            None => self.cx.lit_value(t).is_some(),
        }
    }
}
