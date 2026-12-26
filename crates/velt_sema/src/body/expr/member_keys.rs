//! The constant key of a member access: `o.name`, `o["name"]`, `` o[`name`] ``, and the reads whose
//! key says how they are done (`o.constructor`, `C.name`, `o[Symbol.iterator]`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// `o.name` or `o["name"]` (a constant key, which reads the same field): the object and the
/// name. `None` for `?.` and other expressions.
pub(crate) fn member_view(e: &ast::Expr) -> Option<(&ast::Expr, ast::Ident)> {
    match &e.kind {
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } => Some((object, prop.clone())),
        ast::ExprKind::Index {
            object,
            index,
            more,
            optional: false,
        } if more.is_empty() => Some((
            object,
            ast::Ident {
                name: literal_key(index)?,
                span: index.span,
            },
        )),
        _ => None,
    }
}

/// The key of `o["name"]` / `` o[`name`] ``: a string literal (a template without
/// substitutions).
pub(crate) fn literal_key(index: &ast::Expr) -> Option<String> {
    match &index.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(s.clone()),
        ast::ExprKind::Template { quasis, exprs } if exprs.is_empty() => quasis.first().cloned(),
        ast::ExprKind::Paren(inner) => literal_key(inner),
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// The expression `object.prop`, not one called.
    pub(super) fn member_expr(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        optional: bool,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let special = self
            .prototype_read(object, prop, optional, span)
            .or_else(|| self.ctor_name_read(object, prop, span))
            .or_else(|| self.ctor_value_read(object, prop, optional, span))
            .or_else(|| match prop.name.starts_with("[Symbol.") {
                true => self.symbol_record_member(object, prop, span),
                false => None,
            });
        special.unwrap_or_else(|| self.member(object, prop, optional, exp, want, span))
    }
}
