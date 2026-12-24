//! A property every member of a narrowed union field or element has, read from the value as it
//! is: `while (queue[0].kind === "a") { queue.shift(); console.log(queue[0].kind); }`. A narrowed
//! field or element is checked again where it is read as the members a test left, and stops the
//! program when a call or a write changed it to another; a property each of the union's members
//! has needs no such check, and JavaScript reads the new value's.
//!
//! Only where nothing depends on the type the property has for the narrowed members: where the
//! read is used as it is (`FnCx::as_is_spans`: a log argument, a template), where a `string`, a
//! number, a `boolean` or an `any` is expected, and as the receiver of a string's or a number's
//! member (`xs[0].kind.length`). `const k = xs[0].kind` has the narrowed type, and is checked.

use velt_common::Span;
use velt_syntax::ast;

use super::super::switch::cases::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// `object`, whose `prop` is read at `span`, from the value as it is (module docs); `None`
    /// when the read needs what a test narrowed `object` to.
    pub(super) fn shared_prop_object(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut || self.f.field_tokens.is_empty() {
            return None;
        }
        let as_is = self.raw_read == Some(span) || self.as_is_spans.contains(&span);
        let receiver = self.payload_spans.contains(&span);
        let known = exp.is_some_and(|t| self.is_plain(t) || self.cx.dynamic(t).is_some());
        if !(as_is || known || receiver && exp.is_none()) {
            return None;
        }
        // `x!.kind`: the value is there, or the read stops.
        let (path, asserted) = match &strip_parens(object).kind {
            ast::ExprKind::NonNull(x) => (strip_parens(x), true),
            _ => (strip_parens(object), false),
        };
        let (u, nullable) = self.narrowed_union_path(path)?;
        if nullable && !asserted {
            return None;
        }
        let mut tys = vec![];
        for m in self.cx.union_members(u)? {
            let field = self.cx.field_seen_from(m, &prop.name, None);
            // An interface's, read through its getter (`union_field`).
            let ty = field.map(|(_, t)| t);
            tys.push(ty.or_else(|| self.cx.member_field_ty(m, &prop.name))?);
        }
        let shared = as_is
            || match exp {
                Some(t) => tys.iter().all(|&f| self.converts_to(f, t)),
                None => {
                    let one = self.cx.widened(*tys.first()?);
                    self.is_plain(one) && tys.iter().all(|&t| self.cx.widened(t) == one)
                }
            };
        if !shared {
            return None;
        }
        Some(self.unnarrowed(object))
    }

    /// The union that `object`, `x!` of a path, holds when only a test through an assertion
    /// narrowed it (`xs[0]!.kind === "a"`).
    fn asserted_union(&mut self, object: &ast::Expr) -> Option<TyId> {
        if self.f.asserted_paths.is_empty() {
            return None;
        }
        let ast::ExprKind::NonNull(path) = &strip_parens(object).kind else {
            return None;
        };
        let token = self.existing_field_token(path)?;
        let (u, _) = self.narrowed_union_path(strip_parens(path))?;
        self.f.asserted_paths.contains(&token).then_some(u)
    }

    /// `object`, whose method `name` is called, from the value as it is, when each member of its
    /// union has the method ([`Self::asserted_union`]: `xs[0]!.hi()` after `xs[0]! instanceof C`).
    pub(super) fn shared_method_object(
        &mut self,
        object: &ast::Expr,
        name: &str,
    ) -> Option<hir::Expr> {
        let u = self.asserted_union(object)?;
        let members = self.cx.union_members(u)?;
        let all = members.iter().all(|&m| self.is_method_value(m, name));
        all.then(|| self.unnarrowed(object))
    }

    /// `e`, which pattern `p` takes apart, from the value as it is, when each member of its union
    /// has the properties taken ([`Self::asserted_union`]: `const { kind } = xs[0]!`).
    pub(super) fn shared_pattern_object(
        &mut self,
        e: &ast::Expr,
        p: &ast::Pattern,
    ) -> Option<hir::Expr> {
        let ast::PatternKind::Object { fields, rest: None } = &p.kind else {
            return None;
        };
        let u = self.asserted_union(e)?;
        let members = self.cx.union_members(u)?;
        let all = (fields.iter()).all(|(name, _)| {
            let has = |&m: &TyId| self.cx.field_seen_from(m, &name.name, None).is_some();
            members.iter().all(has)
        });
        all.then(|| self.unnarrowed(e))
    }

    /// The operand `inner` of the assertion `inner!` at `span`, borrowed. A path that a test
    /// narrowed to some members of its union is read as them where that type is needed
    /// (`xs[0]!.n`), and as the value that is there where the union will do: an argument, and any
    /// use without a type when the test was one of `inner!` too.
    pub(super) fn asserted_read(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let narrowed = match self.f.field_tokens.is_empty() {
            true => None,
            false => self.narrowed_union_path(strip_parens(inner)),
        };
        let (Some((u, _)), Some(token)) = (narrowed, self.existing_field_token(inner)) else {
            return self.expr(inner, None, Want::Borrow);
        };
        let soft = self.cast_narrowed(token);
        // A type parameter this argument is still to give (`JSON.stringify(xs[0]!)`) asks for none.
        let exp = exp.filter(|t| !self.cx.ty.has_error(*t));
        if !self.needs_payload(span, exp, want, !soft, u) {
            return self.unnarrowed(inner);
        }
        self.payload_expr(inner, None, Want::Borrow)
    }

    /// Path `e` (or `e!`) read as the union it is declared as, whatever a test left of it.
    fn unnarrowed(&mut self, e: &ast::Expr) -> hir::Expr {
        let test = self.field_test.replace(strip_parens(e).span);
        let h = self.as_is_expr(e, None, Want::Borrow);
        self.field_test = test;
        h
    }

    /// Is `t` a string, a number or a `boolean`, not a literal type of one?
    fn is_plain(&self, t: TyId) -> bool {
        let ty = &self.cx.ty;
        t == ty.str_ || t == ty.f64 || t == ty.bool_
    }
}
