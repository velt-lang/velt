//! What an expression, a type or a definition is: the questions member access asks.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Enum without payloads (casts to its discriminant).
    pub(crate) fn is_c_like_enum(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => self
                .cx
                .enum_info(*d)
                .is_some_and(|e| e.variants.iter().all(|v| v.payload.is_empty())),
            _ => false,
        }
    }

    /// Is `t` a class type (for "use `new`" hints)?
    pub(crate) fn is_class_def(&self, d: DefId) -> bool {
        self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
    }
}

/// The type of `x as const` (the parser's `const` type name).
pub(crate) fn is_as_const(ty: &ast::TypeExpr) -> bool {
    matches!(&ty.kind, ast::TypeExprKind::Named { path, args } if args.is_empty() && path.len() == 1 && path[0].name == "const")
}

/// An integer literal without a suffix, possibly negated or in parentheses (`-1`, `(300)`).
pub(super) fn untyped_int(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Int { suffix: None, .. }) => true,
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        }
        | ast::ExprKind::Paren(expr) => untyped_int(expr),
        _ => false,
    }
}

/// Is `e` a name (in parentheses or not)?
pub(crate) fn is_name(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) => true,
        ast::ExprKind::Paren(inner) => is_name(inner),
        _ => false,
    }
}
