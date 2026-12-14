//! An array literal where a tuple with a spread of a type parameter is expected (`() => [f, 3]`
//! for `() => readonly [Ref<A, R>, ...A]`, #943): it is a tuple, as TypeScript types it, so a
//! call can infer the type parameter from its elements. Only against that expected type: an
//! array literal elsewhere is typed as before.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// The element types an array literal `elems` is checked against where `exp` (a
    /// `TupleRest`) is expected: the fixed elements' types at both ends, unknown (`Error`) for
    /// the elements the spread part takes. `None` for another expected type or a literal with
    /// a spread. One with fewer elements than the fixed ones is reported at `span`, and its
    /// elements are left to their own types.
    pub(super) fn tuple_rest_elems(
        &mut self,
        exp: TyId,
        elems: &[ast::Expr],
        span: Span,
    ) -> Option<Vec<TyId>> {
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
            return Some(vec![unknown; elems.len()]);
        }
        let end = elems.len() - after.len();
        let middle = end - before.len();
        let mut ts = before;
        ts.extend(std::iter::repeat_n(unknown, middle));
        ts.extend(after);
        Some(ts)
    }
}

/// Is `e` an argument checked against the shape of a tuple with a spread whose type parameter
/// a call is still inferring: an array literal, or an arrow (whose result may be one).
pub(super) fn tuple_shaped(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) => tuple_shaped(x),
        ast::ExprKind::Array(_) => true,
        _ => super::args::as_arrow(e).is_some(),
    }
}
