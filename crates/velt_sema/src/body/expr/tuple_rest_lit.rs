//! An array literal where a tuple with a spread of a type parameter is expected (`() => [f, 3]`
//! for `() => readonly [Ref<A, R>, ...A]`, #943): it is a tuple, as TypeScript types it, so a
//! call can infer the type parameter from its elements. Only against that expected type: an
//! array literal elsewhere is typed as before.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// The element types an array literal `elems` is checked against where `exp` (a
    /// `TupleRest`) is expected: the fixed elements' types at both ends, unknown (`Error`) for
    /// the elements the spread part takes. `None` for another expected type or a literal with
    /// a spread. One with fewer elements than the fixed ones is reported at `span`, and is
    /// an error expression (`Err`).
    pub(super) fn tuple_rest_elems(
        &mut self,
        exp: TyId,
        elems: &[ast::Expr],
        span: Span,
    ) -> Option<Result<Vec<TyId>, hir::Expr>> {
        let whole = exp;
        let exp = self.cx.tuple_rest_in(exp)?;
        // Only the tuple itself (or it `| null`) is expected: a union with other members
        // (`[X, ...A] | number[]`) may take a literal this tuple doesn't.
        let alone = self.cx.ty.opt_payload(whole).unwrap_or(whole) == exp;
        let (before, _, after) = self.cx.tuple_rest_parts(exp)?;
        if elems
            .iter()
            .any(|e| matches!(e.kind, ast::ExprKind::Spread(_)))
        {
            return None;
        }
        let unknown = self.cx.ty.error;
        let fixed = before.len() + after.len();
        if elems.len() < fixed {
            if !alone {
                return None;
            }
            self.cx.err(
                format!(
                    "expected a tuple of at least {fixed} elements (those before and after the spread), found {}",
                    elems.len()
                ),
                span,
            );
            // The literal is an error (its elements checked for their own): the call reports
            // nothing more about the type parameter it would have fixed.
            for e in elems {
                self.expr(e, None, crate::body::Want::Move);
            }
            return Some(Err(self.error_expr(span)));
        }
        let end = elems.len() - after.len();
        let middle = end - before.len();
        let mut ts = before;
        ts.extend(std::iter::repeat_n(unknown, middle));
        ts.extend(after);
        Some(Ok(ts))
    }
}

/// Is `e` an argument checked against the shape of a tuple with a spread whose type parameter
/// a call is still inferring: an array literal (also `as const`, or inside an object or array
/// literal, as for `{ t: [string, ...A] }` or `[string, ...A][]`), or an arrow (whose result
/// may be one).
pub(super) fn tuple_shaped(e: &ast::Expr) -> bool {
    super::args::as_arrow(e).is_some() || holds_literal(e)
}

/// Is `e` an array literal, or an object literal or `as const` holding one: checked with the
/// open shape for as long as the argument is (`args`), since its fields' expected types are
/// made while it is checked.
pub(super) fn holds_literal(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) => holds_literal(x),
        ast::ExprKind::Array(_) => true,
        ast::ExprKind::Cast { expr, ty } => super::member::is_as_const(ty) && holds_literal(expr),
        ast::ExprKind::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(_, v) => holds_literal(v),
            _ => false,
        }),
        _ => false,
    }
}
