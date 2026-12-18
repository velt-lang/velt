//! Reads of a value whose type is a tuple with a spread of a type parameter (`t: [X, ...A]` in
//! a generic body, #943), as TypeScript allows them: an element of the fixed elements before
//! the spread has its own type and is at its own place in every instantiation (`t[0]` is an
//! `X`), and `t.length` is a `number`, read per instantiation through an `any`. Other uses
//! (an index past those elements, which moves with `A`'s length, iteration, spreads, array
//! methods, destructuring, an array expected) are refused as not supported yet (#943).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::member::base_mode;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H};

impl FnCx<'_, '_> {
    /// `t[k]` on a `[X, ...A]` value: the element when `k` is a literal within the elements
    /// before the spread, an error otherwise. `Err(obj)` for a value of another type.
    pub(super) fn tuple_rest_index(
        &mut self,
        mut obj: hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((before, _, _)) = self.open_tuple_rest(obj.ty) else {
            return Err(obj);
        };
        let k = match &index.kind {
            ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => Some(*value as usize),
            _ => None,
        };
        let Some((k, ety)) = k.and_then(|k| before.get(k).map(|t| (k, *t))) else {
            let what = "reading an element by a variable index or past the spread";
            self.refuse_tuple_rest(obj.ty, what, index.span);
            return Ok(self.error_expr(span));
        };
        set_place_mode(&mut obj, base_mode(want));
        let mode = self.use_mode(ety, want);
        let kind = H::Field {
            base: Box::new(obj),
            index: k as u32,
            mode,
        };
        Ok(self.mk(kind, ety, span))
    }

    /// `t.length` on a `[X, ...A]` value: a `number`, the instantiation's tuple length read
    /// through an `any`. `Err(obj)` for another member or value.
    pub(super) fn tuple_rest_member(
        &mut self,
        obj: hir::Expr,
        name: &str,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if name != "length" || want == Want::BorrowMut || self.open_tuple_rest(obj.ty).is_none() {
            return Err(obj);
        }
        let boxed = self.generic_as_any(obj)?;
        let read = match self.dynamic_get(boxed, name, want, span) {
            Ok(h) => h,
            Err(_) => return Ok(self.error_expr(span)),
        };
        let f64_ = self.cx.ty.f64;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![read], f64_, span))
    }

    /// Refuses operation `what` (`for...of`, a spread, a method, `[...]` destructuring, an
    /// array type expected) on a value of type `t` when that is a tuple with a spread of a
    /// type parameter, as not supported yet (#943): `true` when reported. None of them reaches
    /// the conversion to an array through an `any`, which a boxed tuple doesn't make.
    pub(crate) fn refuse_tuple_rest(&mut self, t: hir::TyId, what: &str, span: Span) -> bool {
        if self.open_tuple_rest(t).is_none() {
            return false;
        }
        let tn = self.cx.display(t);
        self.cx.error(
            Diagnostic::error(
                format!("{what} is not supported yet (#943) on `{tn}`, a tuple with a spread of a type parameter"),
                span,
            )
            .with_note("in a generic body, read the elements before the spread by index (`t[0]`) and `t.length`, or pass the value on where the same tuple type is expected"),
        );
        true
    }

    /// The parts of `t` when it is a `TupleRest` whose spread still mentions a type parameter.
    pub(super) fn open_tuple_rest(
        &self,
        t: hir::TyId,
    ) -> Option<(Vec<hir::TyId>, hir::TyId, Vec<hir::TyId>)> {
        let parts = self.cx.tuple_rest_parts(t)?;
        self.cx.has_type_params(parts.1).then_some(parts)
    }
}
