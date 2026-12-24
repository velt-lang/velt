//! A field of a literal type read on an assertion, `(x as Circle).kind` with `kind: "circle"`
//! (#6393). `as` converts nothing in JavaScript, so the read gives what `x` holds, as in a type
//! guard's `(x as Circle).kind === "circle"`. A value of a literal type has no bits, so a read by
//! the asserted type would give the type's literal for any `x`.
//!
//! Where the value itself will do, the read has the type `any`: an operand of `===`, `!==`, `==`
//! or `!=`, a `switch`, a condition, a nullish or `typeof` test, and where an `any` or `unknown`
//! is expected. Anywhere else it is that value checked as the literal type: a `TypeError` for
//! another one, from the read itself or from the assertion's conversion. On a union with the
//! asserted type as a member the value comes from a match (`cast_member.rs`), or is the union's
//! own discriminant where every member has one ([`FnCx::asserted_discriminant`]); on anything
//! else it comes through `any`.
//!
//! `(x as Circle)["kind"]`, an element of a tuple (`(l as ["a", number])[0]`) and a field after the
//! first (`(x as Deep).shape.kind`) are such reads too.
//!
//! A read whose own type is the same literal type (`(c as Base).kind` of a `c: Circle`) keeps it:
//! nothing can differ, and a comparison folds.

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::cast_member::{is_plain_read, CastTest};
use super::object_builtins::strip_parens;
use super::type_tests::LitEq;
use crate::body::narrow::literal_of;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The assertion a path of fields starts at (`(x as M).a.b`): what it asserts, its type, and the
/// fields after it.
struct Asserted<'a> {
    value: &'a ast::Expr,
    ty: &'a ast::TypeExpr,
    path: Vec<String>,
}

fn asserted(object: &ast::Expr) -> Option<Asserted<'_>> {
    let object = strip_parens(object);
    match &object.kind {
        ast::ExprKind::Cast { expr, ty } => Some(Asserted {
            value: expr,
            ty,
            path: vec![],
        }),
        ast::ExprKind::NonNull(x) => asserted(x),
        ast::ExprKind::Call { .. } => asserted(satisfied(object)?),
        _ => {
            let read = field_read(object)?;
            let mut a = asserted(read.object)?;
            a.path.push(read.key()?.name);
            Some(a)
        }
    }
}

/// `e` of `e satisfies T`, which the parser writes as a call.
fn satisfied(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Call { callee, args, .. } => match (&callee.kind, &args[..]) {
            (ast::ExprKind::Ident(f), [x]) if f.name == velt_common::std_hook!(satisfies) => {
                Some(x)
            }
            _ => None,
        },
        _ => None,
    }
}

/// A read of a field: `object.prop`, `object["prop"]` or a tuple's `object[0]`, or one with `?.`.
#[derive(Clone, Copy)]
pub(super) struct FieldRead<'a> {
    pub object: &'a ast::Expr,
    pub at: At<'a>,
    pub optional: bool,
}

#[derive(Clone, Copy)]
pub(super) enum At<'a> {
    Prop(&'a ast::Ident),
    Index(&'a ast::Expr),
}

impl FieldRead<'_> {
    /// The field's name (an element's index as its text); `None` for a computed one.
    fn key(&self) -> Option<ast::Ident> {
        let (name, span) = match self.at {
            At::Prop(p) => return Some(p.clone()),
            At::Index(i) => match &i.kind {
                ast::ExprKind::Lit(ast::Lit::Str(s)) => (s.clone(), i.span),
                ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => (value.to_string(), i.span),
                _ => return None,
            },
        };
        Some(ast::Ident { name, span })
    }

    /// The read with `object` in the place of its own.
    fn of(&self, object: ast::Expr, span: Span) -> ast::Expr {
        let (object, optional) = (Box::new(object), self.optional);
        let kind = match self.at {
            At::Prop(prop) => ast::ExprKind::Member {
                object,
                prop: prop.clone(),
                optional,
            },
            At::Index(index) => ast::ExprKind::Index {
                object,
                index: Box::new(index.clone()),
                more: vec![],
                optional,
            },
        };
        synth(kind, span)
    }
}

fn field_read(e: &ast::Expr) -> Option<FieldRead<'_>> {
    match &e.kind {
        ast::ExprKind::Member {
            object,
            prop,
            optional,
        } => Some(FieldRead {
            object,
            at: At::Prop(prop),
            optional: *optional,
        }),
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional,
        } if more.is_empty() => Some(FieldRead {
            object,
            at: At::Index(index),
            optional: *optional,
        }),
        _ => None,
    }
}

/// `object` with the assertion it starts at made one to `any`.
fn as_any(object: &mut ast::Expr) {
    if let Some(x) = satisfied(object) {
        *object = x.clone();
    }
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
        ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => {
            as_any(object)
        }
        _ => {}
    }
}

/// The spans of `es` (parentheses stripped) that read a field of an assertion.
fn asserted_reads(es: &[&ast::Expr]) -> Vec<Span> {
    let reads = |e: &ast::Expr| field_read(e).is_some_and(|r| asserted(r.object).is_some());
    (es.iter().map(|e| strip_parens(e)))
        .filter(|e| reads(e))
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
        let read = field_read(e).filter(|r| !r.optional)?;
        let ast::ExprKind::Cast { expr, .. } = &strip_parens(read.object).kind else {
            return None;
        };
        let key = read.key()?;
        let from = self.asserted_from(expr)?;
        self.cx.union_def(from)?;
        for m in self.cx.union_members(from)? {
            let field = self.cx.member_field_ty(m, &key.name)?;
            self.cx.lit_value(field)?;
        }
        Some(read.of((**expr).clone(), e.span))
    }

    /// The type of the value `e` an assertion is made of, where checking `e` twice is quick.
    fn asserted_from(&mut self, e: &ast::Expr) -> Option<TyId> {
        match self.peek_ty(e) {
            Some(t) => Some(t),
            None if is_plain_read(e) => self.trial_type(e),
            None => None,
        }
    }

    /// The value `e` reads, where it is such a read that is compared or switched on.
    pub(crate) fn asserted_value(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let e = strip_parens(e);
        let read = field_read(e)?;
        let mark = self.cast_literal_reads.len();
        self.cast_literal_reads.push(e.span);
        let h = self.cast_literal_read(read, None, Want::Borrow, e.span);
        self.cast_literal_reads.truncate(mark);
        h
    }

    /// `read`, where its object is an assertion, or a path of fields on one, and the field is of a
    /// literal type there (module docs); `None` for any other read.
    pub(super) fn cast_literal_read(
        &mut self,
        read: FieldRead<'_>,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut {
            return None;
        }
        let a = asserted(read.object)?;
        let key = read.key()?;
        let mark = self.cx.diags.len();
        let target = self.resolve(a.ty);
        self.cx.diags.truncate(mark);
        let path: Vec<&str> = (a.path.iter().map(|p| &**p)).chain([&*key.name]).collect();
        let field = self.path_type(target, &path)?;
        if !self.only_literals(field) {
            return None;
        }
        let mut value = strip_parens(a.value);
        while let ast::ExprKind::Cast { expr, .. } = &value.kind {
            value = strip_parens(expr);
        }
        let from = self.asserted_from(value);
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
        let direct = a.path.is_empty() && union;
        // Where the assertion itself stops for another value, its own read stays: a union's member,
        // and an interface with methods, whose conversion checks the literal.
        let checks = direct || matches!(self.cx.ty.kind(target), TyKind::Dyn(..));
        if checks && !raw {
            return None;
        }
        let h = match direct {
            true => {
                let any = Some((span, CastTest::Any));
                let outer = std::mem::replace(&mut self.cast_member_test, any);
                let h = self.cast_member_read(read.object, &key, read.optional, want, span);
                self.cast_member_test = outer;
                h.filter(|h| self.cx.dynamic(h.ty).is_some())
            }
            false => None,
        };
        let h = match h {
            Some(h) => h,
            None => {
                let mut object = read.object.clone();
                as_any(&mut object);
                self.expr(&read.of(object, span), None, Want::Borrow)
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
                let t = match read.optional {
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
            let f = match self.cx.ty.kind(m) {
                TyKind::Tuple(ts) => *ts.get(name.parse::<usize>().ok()?)?,
                _ => self.cx.member_field_ty(m, name)?,
            };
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
