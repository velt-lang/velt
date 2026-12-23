//! A property every member of a narrowed union field or element has, read from the value as it
//! is: `while (queue[0].kind === "a") { queue.shift(); console.log(queue[0].kind); }`. A narrowed
//! field or element is checked again where it is read as the members a test left, and stops the
//! program when a call or a write changed it to another; a property each of the union's members
//! has needs no such check, and JavaScript reads the new value's.
//!
//! Only where the property's own type for the narrowed members isn't needed: where the read is
//! used as it is (`FnCx::as_is_spans`: a log argument, a template), and for an element at an index
//! or key (`xs[0].kind`), where no type is expected or one each member's property converts to,
//! when they are all of one primitive type (`"a"` and `"b"`: a `string`).

use velt_syntax::ast;

use super::super::switch::cases::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// `object.prop` read from the value of `object` as it is (module docs); `None` when the
    /// read needs what a test narrowed `object` to.
    pub(super) fn shared_prop_object(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        exp: Option<TyId>,
        want: Want,
        span: velt_common::Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut || self.f.field_tokens.is_empty() {
            return None;
        }
        let as_is = self.raw_read == Some(span) || self.as_is_spans.contains(&span);
        let shared = self.shared_props(object, &[&prop.name], (as_is, exp));
        shared.then(|| self.unnarrowed(object))
    }

    /// The initializer `e` that pattern `p` takes apart, as it is, when the pattern takes only
    /// properties each member of its union has (`const { kind } = xs[0]`).
    pub(super) fn shared_pattern_init(
        &mut self,
        e: &ast::Expr,
        p: &ast::Pattern,
    ) -> Option<hir::Expr> {
        let ast::PatternKind::Object { fields, rest: None } = &p.kind else {
            return None;
        };
        if self.f.field_tokens.is_empty() {
            return None;
        }
        let names: Vec<&str> = fields.iter().map(|(name, _)| name.name.as_str()).collect();
        let shared = self.shared_props(e, &names, (false, None));
        shared.then(|| self.unnarrowed(e))
    }

    /// Path `e` read as its declared union, whatever a test left of it.
    fn unnarrowed(&mut self, e: &ast::Expr) -> hir::Expr {
        let test = self.field_test.replace(strip_parens(e).span);
        let h = self.as_is_expr(e, None, Want::Borrow);
        self.field_test = test;
        h
    }

    /// Is `e` a path a test narrowed to some members of a union, each of whose members has the
    /// properties `names`, so that they can be read without the narrowing? `as_is`: the value read
    /// is used as it is; `exp`: the type expected of it.
    fn shared_props(
        &mut self,
        e: &ast::Expr,
        names: &[&str],
        (as_is, exp): (bool, Option<TyId>),
    ) -> bool {
        let Some((u, element)) = self.narrowed_union_path(strip_parens(e)) else {
            return false;
        };
        if !as_is && !element {
            return false;
        }
        let members = self.cx.union_members(u).unwrap_or_default();
        names.iter().all(|name| {
            let mut tys = Vec::with_capacity(members.len());
            for &m in &members {
                let field = self.cx.field_seen_from(m, name, None).map(|(_, t)| t);
                // An interface's, read through its getter (`union_field`).
                match field.or_else(|| self.cx.member_field_ty(m, name)) {
                    Some(t) => tys.push(t),
                    None => return false,
                }
            }
            as_is
                || match exp {
                    Some(t) => tys.iter().all(|&f| self.converts_to(f, t)),
                    None => {
                        let one = tys.first().map(|&t| self.cx.widened(t));
                        one.is_some_and(|o| self.is_text_or_number(o))
                            && tys.iter().all(|&t| Some(self.cx.widened(t)) == one)
                    }
                }
        })
    }

    /// Is `t` a string, a number or a `boolean`?
    fn is_text_or_number(&self, t: TyId) -> bool {
        let ty = &self.cx.ty;
        t == ty.str_ || t == ty.f64 || t == ty.bool_
    }
}
