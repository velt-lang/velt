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

    /// The operand `inner` of the assertion `inner!` at `span`, borrowed. A path that a test
    /// narrowed to some members of its union is read as them only where that type is needed
    /// (`xs[0]!.n`), and as the value that is there in an argument or a variable of the union's
    /// type; an element's payload otherwise.
    pub(super) fn asserted_read(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if !self.f.field_tokens.is_empty() {
            if let Some((u, _)) = self.narrowed_union_path(strip_parens(inner)) {
                if !self.needs_payload(span, exp, want, true, u) {
                    return self.unnarrowed(inner);
                }
            }
        }
        match strip_parens(inner).kind {
            ast::ExprKind::Index { .. } => self.payload_expr(inner, None, Want::Borrow),
            _ => self.expr(inner, None, Want::Borrow),
        }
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
