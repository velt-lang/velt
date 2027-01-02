//! Reads of a tuple as the array it is in JavaScript, besides its methods (`tuple_text.rs`):
//! `for (const x of t)`, `Array.from(t)`, `new Set(t)`, an `Iterable<T>` parameter, `t[i]` with a
//! computed index, and `ts.flat()` of an array of tuples. The elements' type is their union, as
//! TypeScript types them.
//!
//! What walks the tuple reads the view of it a read-only array is (`tuple_to_array.rs`), so a
//! write to `t` during a loop shows, as in Node. A computed index picks the element in a chain of
//! comparisons, so nothing is made for it; past the end it stops as an array does.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The union of the elements' types of the tuple type `t` (`None` for another type, or `[]`).
    pub(in crate::body) fn tuple_elem(&mut self, t: TyId, span: Span) -> Option<TyId> {
        let TyKind::Tuple(elems) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        if elems.is_empty() || elems.iter().any(|&e| self.cx.ty.has_error(e)) {
            return None;
        }
        Some(self.cx.union_of(&elems, false, span))
    }

    /// The tuple `h` as a read-only array of its elements; any other value (or a tuple there is
    /// no view of) as it is.
    pub(in crate::body) fn tuple_as_elements(&mut self, h: hir::Expr) -> hir::Expr {
        let Some(elem) = self.tuple_elem(h.ty, h.span) else {
            return h;
        };
        let view = self.cx.ty.readonly_array(elem);
        self.try_coerce(h, view).unwrap_or_else(|h| h)
    }

    /// The tuple `h`, or an array of another element type, where the `Iterable<T>` `exp` is
    /// expected: a `readonly T[]` view of it. `Err` gives any other value back.
    pub(super) fn tuple_as_iterable(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let of = match self.cx.ty.kind(h.ty) {
            TyKind::Tuple(_) => None,
            TyKind::Array(e) => Some(*e),
            _ => return Err(h),
        };
        let Some(elem) = self.cx.iterable_elem(exp) else {
            return Err(h);
        };
        if let Some(of) = of {
            let other = |s: &Self, t| s.cx.dynamic(t).is_some() || s.cx.has_type_params(t);
            if of == elem || other(self, of) || other(self, elem) {
                return Err(h);
            }
        }
        let view = self.cx.ty.readonly_array(elem);
        let view = self.try_coerce(h, view)?;
        self.try_coerce(view, exp)
    }

    /// `t[index]` of the tuple `obj` with `n` elements where `index` is no literal: `index === 0 ?
    /// t[0] : index === 1 ? t[1] : …`, both evaluated once, and past the end what an array gives.
    /// `Err` gives `obj` back when `index` is no number.
    pub(super) fn tuple_computed_index(
        &mut self,
        obj: hir::Expr,
        n: usize,
        index: &ast::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(elem) = self.tuple_elem(obj.ty, span) else {
            return Err(obj);
        };
        let obj = self.share_if_place(obj);
        // Checked once: an index in an index (`t[t[i]]`) would double the work at each level.
        let i = self.expr(index, None, Want::Borrow);
        let t = self.cx.widened(i.ty);
        if !self.cx.ty.is_numeric(t) {
            if !self.cx.ty.has_error(t) {
                self.cx.err(
                    "a tuple's index must be a number within the tuple's length",
                    index.span,
                );
            }
            return Ok(self.error_expr(span));
        }
        Ok(self.with_temp("<tuple>", obj, span, span, |s, t| {
            s.with_temp("<index>", i, index.span, span, |s, i| {
                let int = |k: usize| {
                    let value = k as u128;
                    let suffix = None;
                    synth(
                        E::Lit(ast::Lit::Int {
                            value: velt_common::U128::new(value),
                            suffix,
                        }),
                        span,
                    )
                };
                let at = |of: ast::Expr, index: ast::Expr| {
                    let kind = E::Index {
                        object: Box::new(of),
                        index: Box::new(index),
                        more: vec![],
                        optional: false,
                    };
                    synth(kind, span)
                };
                // What reading past the end of an array stops with.
                let quasis = vec![
                    format!("index out of bounds: the len is {n} but the index is "),
                    String::new(),
                ];
                let exprs = vec![i.clone()];
                let msg = synth(E::Template { quasis, exprs }, span);
                let past = super::ctor_objects::call_ident("panic", vec![msg], span);
                let pick = (0..n).rev().fold(past, |els, k| {
                    let test = E::Binary {
                        op: ast::BinaryOp::StrictEq,
                        lhs: Box::new(i.clone()),
                        rhs: Box::new(int(k)),
                    };
                    let kind = E::Cond {
                        cond: Box::new(synth(test, span)),
                        then: Box::new(at(t.clone(), int(k))),
                        els: Box::new(els),
                    };
                    synth(kind, span)
                });
                s.expr_coerce(&pick, elem, Want::Move)
            })
        }))
    }

    /// `ts.flat()` of an array `recv` of tuples: `ts.map((t) => [...t]).flat()`. `Err` gives any
    /// other receiver back, one of read-only arrays (`flat()` or `join()` of a
    /// `(readonly T[])[]`, #5960) as the array of arrays it only reads.
    pub(super) fn flat_of_tuples(
        &mut self,
        mut recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if matches!(prop.name.as_str(), "flat" | "join") {
            if let Some(e) = self.cx.ty.array_elem(recv.ty) {
                let e = self.cx.ty.mutable_twin(e);
                recv.ty = self.cx.ty.array(e);
            }
        }
        let tuples = prop.name == "flat"
            && args.is_empty()
            && (self.cx.ty.array_elem(recv.ty)).is_some_and(|e| self.tuple_elem(e, span).is_some());
        if !tuples {
            return Err(recv);
        }
        let recv = self.share_if_place(recv);
        Ok(self.with_temp("<tuples>", recv, span, span, |s, ts| {
            let row = super::ctor_objects::ident_expr("#t", span);
            let copy = synth(E::Array(vec![synth(E::Spread(Box::new(row)), span)]), span);
            let arrow = E::Arrow {
                type_params: vec![].into(),
                params: vec![super::ctor_objects::arrow_param("#t", false, span)].into(),
                ret: None,
                throws: None,
                body: ast::ArrowBody::Expr(Box::new(copy)),
                is_async: false,
            };
            let map = ast::Ident {
                name: "map".into(),
                span,
            };
            let rows = s.member_call(ts, &map, false, &[], &[synth(arrow, span)], None, span);
            s.method_call_on(rows, prop, &[], &[], None, span)
        }))
    }
}
