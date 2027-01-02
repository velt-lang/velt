//! Reads of a value whose type is a tuple with a spread of a type parameter (`t: [X, ...A]` in
//! a generic body, #943), as TypeScript allows them: an element of the fixed elements before
//! the spread has its own type and is at its own place in every instantiation (`t[0]` is an
//! `X`), and `t.length` is a `number`, read per instantiation through an `any`. Where a read-only
//! array is expected (`readonly unknown[]`), it is a view of each instantiation's tuple
//! ([`FnCx::tuple_rest_fits`]). Other uses (an index past those elements, which moves with
//! `A`'s length, iteration, spreads, array methods, destructuring, a mutable array expected)
//! are refused as not supported yet (#943).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::member::base_mode;
use crate::any::Dynamic;
use crate::array_rest::ArrayRest;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::ctx::Ctx;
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
            ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => Some(value.get() as usize),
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

    /// Refuses operation `what` (`for...of`, a spread, a method, `[...]` destructuring, a
    /// mutable array or another type expected) on a value of type `t` when that is a tuple with
    /// a spread of a type parameter, as not supported yet (#943): `true` when reported.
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

    /// Is `t` a `[X, ...A, Y]` whose every element fits the element type `u` of a read-only
    /// array: `u` is `unknown` or `any`, or the fixed elements fit it and so do the elements of
    /// the spread's constraint (`A extends readonly E[]`)? Its value is then a view of each
    /// instantiation's tuple as `readonly u[]` (`readonly_array_cast.rs`), as TypeScript lets
    /// such a tuple be one.
    pub(super) fn tuple_rest_fits(&mut self, t: hir::TyId, u: hir::TyId) -> bool {
        let Some((before, part, after)) = self.open_tuple_rest(t) else {
            return false;
        };
        if matches!(self.cx.dynamic(u), Some(Dynamic::Any | Dynamic::Unknown)) {
            return true;
        }
        let Some(e) = self.spread_element(part) else {
            return false;
        };
        let fixed: Vec<hir::TyId> = before.into_iter().chain(after).collect();
        fixed.into_iter().chain([e]).all(|x| self.converts_to(x, u))
    }

    /// The element type of the constraint of the spread type parameter `part` (`A extends
    /// readonly E[]`), which each of its elements is assignable to.
    fn spread_element(&mut self, part: hir::TyId) -> Option<hir::TyId> {
        let hir::TyKind::Param(n) = *self.cx.ty.kind(part) else {
            return None;
        };
        let bound = self.cx.constraint_of(n)?;
        let bound = self.cx.ty.mutable_twin(bound);
        match *self.cx.ty.kind(bound) {
            hir::TyKind::Array(e) => Some(e),
            _ => None,
        }
    }

    /// Is `t` a `[X, ...A, Y]` that a tuple type with an array rest of types by position `parts`
    /// (an array of `elem`s) takes in every instantiation: the elements before the spread fill
    /// the target's own positions, and those of the spread's constraint and after it fit its
    /// rest? Its value is then a view of each instantiation's tuple, as where a read-only array is
    /// expected (sigx's `readonly [Ref<A, R>, ...A]` as `readonly [Ref<never, unknown>,
    /// ...KeyTuple]`, #4885).
    pub(super) fn tuple_rest_by_position(
        &mut self,
        t: hir::TyId,
        parts: &ArrayRest,
        elem: hir::TyId,
    ) -> bool {
        let Some((mut xs, part, after)) = self.open_tuple_rest(t) else {
            return false;
        };
        // Past them an element's place moves with the spread's length.
        if xs.len() < parts.0.len() {
            return false;
        }
        let Some(e) = self.spread_element(part) else {
            return false;
        };
        xs.push(e);
        xs.extend(after);
        (xs.iter().enumerate()).all(|(k, &x)| self.element_viewed(x, Ctx::array_rest_at(parts, k)))
            && self.unread_in(&xs, elem).is_none()
    }

    /// Reports a `[X, ...A]` value `found` where an array type is expected that it doesn't
    /// convert to: a read-only array whose element type its elements don't all fit (a
    /// mismatch, as TypeScript's TS2322), or a mutable array, which would be each
    /// instantiation's tuple (refused as for any existing tuple, `tuple_to_array.rs`). `true`
    /// when reported.
    pub(crate) fn tuple_rest_array_error(
        &mut self,
        found: &hir::Expr,
        expected: hir::TyId,
    ) -> bool {
        if self.open_tuple_rest(found.ty).is_none() {
            return false;
        }
        let core = self.cx.ty.core(expected).unwrap_or(expected);
        let hir::TyKind::Array(u) = *self.cx.ty.kind(core) else {
            return false;
        };
        let (f, a) = (self.cx.display(found.ty), self.cx.display(core));
        let misfit = format!(
            "an element `{f}` may hold, of its fixed elements or of its spread's constraint, doesn't fit `{}`",
            self.cx.display(u)
        );
        let d = match self.cx.ty.is_readonly_array(core) {
            true => Diagnostic::error("mismatched types", found.span)
                .with_note(format!("expected {}, found {f}", self.cx.display(expected)))
                .with_note(misfit),
            false => {
                // Suggest the read-only array only where the tuple converts to it.
                let alt = match self.tuple_rest_fits(found.ty, u) {
                    true => format!("take a `readonly {a}`, which it converts to"),
                    false => format!("{misfit}, so a `readonly {a}` is refused too"),
                };
                Diagnostic::error(
                    format!("cannot use `{f}`, a tuple with a spread of a type parameter, as the mutable array `{a}`"),
                    found.span,
                )
                .with_note("the array would be the same value as each instantiation's tuple, as in JavaScript, and a tuple's length is fixed: a `push` or `pop` through the array could not change it")
                .with_note(alt)
            }
        };
        self.cx.error(d);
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
