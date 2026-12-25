//! The element type of an array literal with no type from context whose elements all have
//! literal types that TypeScript does not widen (#5562, `crate::body::kept_literals`): their union,
//! where the program needs it. `"x" as const` is such an element, and so is a value whose
//! declared type is a literal type or a union of them (`[v.kind]`). One plain literal (`"x"`),
//! or a `const` declared from one (`widening_consts`), widens the whole array: `["ltr" as
//! const, "rtl"]` is a `string[]`.

use velt_common::Span;
use velt_syntax::ast;

use super::member::is_as_const;
use super::object_builtins::strip_parens;
use crate::body::narrow::{literal_of, nothing_word};
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// The element type of array literal `elems` at `span` when all its elements keep their
    /// literal types (module docs), with each checked into `out`. `None` leaves in `out` the
    /// elements checked before one that does not, each as the literal's check would have it.
    pub(super) fn kept_elems(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        span: Span,
    ) -> Option<TyId> {
        if !self.cx.keeps_literals(span) {
            return None;
        }
        let mut tys: Vec<TyId> = vec![];
        for (i, e) in elems.iter().enumerate() {
            if nothing_word(e).is_some() {
                continue;
            }
            // As the literal's check has it: the first one alone, the others against its type.
            let hint = tys.first().map(|&t| self.cx.widened(t));
            let (h, t) = self.kept_elem(e, hint);
            out[i] = Some(h);
            tys.push(t?);
        }
        if tys.is_empty() {
            return None;
        }
        tys.extend(self.cx.kept_literals_with(span));
        let u = self.join_kept(&tys, span);
        Some(self.with_literal_nothings(elems, u))
    }

    /// The array literal of `elems`, checked in `out`, of element type `elem`
    /// ([`Self::kept_elems`]).
    pub(super) fn kept_array(
        &mut self,
        elems: &[ast::Expr],
        out: Vec<Option<hir::Expr>>,
        elem: TyId,
        span: Span,
    ) -> hir::Expr {
        let hs = (elems.iter().zip(out))
            .map(|(e, h)| match h {
                Some(h) => self.coerce(h, elem),
                None => self.expr_coerce(e, elem, Want::Move),
            })
            .collect();
        let ty = self.cx.ty.array(elem);
        self.mk(hir::ExprKind::ArrayLit(hs), ty, span)
    }

    /// Element `e`, checked (against `hint` when it has no literal type of its own), and the
    /// literal types it keeps.
    pub(super) fn kept_elem(
        &mut self,
        e: &ast::Expr,
        hint: Option<TyId>,
    ) -> (hir::Expr, Option<TyId>) {
        let lit = self.as_const_type(e);
        let h = match strip_parens(e) {
            // `c ? ("a" as const) : ("b" as const)`: its arms keep theirs (`ternary.rs`).
            c if matches!(c.kind, ast::ExprKind::Cond { .. }) => {
                let arms = self.kept_arms.replace(c.span);
                let plain = std::mem::replace(&mut self.kept_plain_arms, false);
                let h = self.expr(e, None, Want::Move);
                (self.kept_arms, self.kept_plain_arms) = (arms, plain);
                h
            }
            // A narrowed module variable or field is read as it is (`mixed_elem`).
            _ if hint.is_some() && self.as_is_source(e) && !self.names_element_copy(e) => {
                self.as_is_expr(e, hint, Want::Move)
            }
            _ => self.expr(e, lit.or(hint), Want::Move),
        };
        let keeps = self.cx.widened(h.ty) != h.ty && !self.widening_expr(e);
        let t = keeps.then_some(h.ty);
        (h, t)
    }

    /// The element type of `[...xs, ...ys]` with no type from context, of elements `cur` and
    /// `et`: their union when they differ only in literal types (`("ltr" | "rtl")[]` and
    /// `string[]` spread into a `string[]`), else `cur`.
    pub(super) fn join_literal_sources(&mut self, cur: TyId, et: TyId, span: Span) -> TyId {
        // An `f32[]` and a `number[]`: numbers.
        if self.is_f32(cur) && et == self.cx.ty.f64 {
            return et;
        }
        let wide = self.cx.widened(cur);
        if cur == et || cur == wide || wide != self.cx.widened(et) {
            return cur;
        }
        match et == wide {
            true => wide,
            false => self.cx.union_of(&[cur, et], false, span),
        }
    }

    /// The element type of `[["ltr" as const], ["rtl" as const]]`, whose elements `elems` are
    /// array literals of types `tys` that differ only in the literal types they keep: arrays of
    /// the union of those, where TypeScript has a union of arrays (`"ltr"[] | "rtl"[]`). It
    /// gives the same elements, and has every method of an array (`flat`).
    pub(super) fn join_kept_rows(
        &mut self,
        elems: &[ast::Expr],
        tys: &[TyId],
        span: Span,
    ) -> Option<TyId> {
        let mut rows = vec![];
        for (e, &t) in elems.iter().zip(tys) {
            let ast::ExprKind::Array(xs) = &strip_parens(e).kind else {
                return None;
            };
            rows.push((xs, self.cx.ty.array_elem(t)?));
        }
        let parts: Vec<TyId> = rows.iter().map(|r| r.1).collect();
        let wide = self.cx.widened(*parts.first()?);
        let literals = parts.iter().all(|&p| self.cx.widened(p) == wide);
        if literals && parts.contains(&wide) {
            // `[[v.kind], ["none"]]`: plain strings in one row make it a `string[][]`.
            return Some(self.cx.ty.array(wide));
        }
        let elem = if literals {
            self.join_kept(&parts, span)
        } else {
            let inner: Vec<ast::Expr> = rows.iter().flat_map(|r| r.0.iter().cloned()).collect();
            let tys: Vec<TyId> = (rows.iter())
                .flat_map(|r| std::iter::repeat_n(r.1, r.0.len()))
                .collect();
            self.join_kept_rows(&inner, &tys, span)?
        };
        Some(self.cx.ty.array(elem))
    }

    /// The literals that the elements of an array literal could keep so far (`None`: one of them
    /// keeps none), with those of the next, `e` checked as a `ty`.
    pub(super) fn kept_beside(
        &mut self,
        kept: Option<Vec<hir::LitValue>>,
        e: &ast::Expr,
        ty: TyId,
    ) -> Option<Vec<hir::LitValue>> {
        let mut kept = kept?;
        if nothing_word(e).is_none() {
            let more = may_keep(e).then(|| self.kept_values(e, ty));
            kept.extend(more.flatten()?);
        }
        Some(kept)
    }

    /// Notes the array literal at `span` if its elements could keep literal types
    /// ([`Self::kept_beside`], `crate::body::kept_literals`).
    pub(super) fn note_kept(&mut self, kept: Option<Vec<hir::LitValue>>, span: Span) {
        if let Some(ls) = kept.filter(|ls| !ls.is_empty()) {
            self.cx.note_kept_candidate(span, ls);
        }
    }

    /// Notes the array literal at `span`, whose elements are expected to be `elem`, if they could
    /// keep literal types: the type may be a literal's beside it (`[["ltr" as const], ["rtl" as
    /// const]]`), which then keeps them too. Which they are is not known for `[v.kind]`, whose
    /// elements are not checked yet.
    pub(super) fn note_kept_expected(&mut self, elems: &[ast::Expr], elem: TyId, span: Span) {
        let base = self.cx.ty.core(elem).unwrap_or(elem);
        let wide = base == self.cx.ty.str_ || base == self.cx.ty.bool_;
        let may = |e: &ast::Expr| nothing_word(e).is_some() || may_keep(e);
        if (wide || self.cx.ty.is_numeric(base)) && elems.iter().all(may) {
            let mut literals = vec![];
            for e in elems {
                let t = self.as_const_type(e);
                literals.extend(t.and_then(|t| self.cx.literals_of(t)).into_iter().flatten());
            }
            self.cx.note_kept_candidate(span, literals);
        }
    }

    /// The literals element `e`, checked as a `ty`, could keep.
    fn kept_values(&mut self, e: &ast::Expr, ty: TyId) -> Option<Vec<hir::LitValue>> {
        if let ast::ExprKind::Cond { then, els, .. } = &strip_parens(e).kind {
            let mut ls = self.kept_values(then, ty)?;
            ls.extend(self.kept_values(els, ty)?);
            return Some(ls);
        }
        if let Some(t) = self.as_const_type(e) {
            return self.cx.literals_of(t);
        }
        match self.cx.widened(ty) == ty || self.widening_expr(e) {
            true => None,
            false => self.cx.literals_of(ty),
        }
    }

    /// The literal type of the plain literal `e` under an `as const`, `"b"` of `{ t: "b" as const }`
    /// or of `{ t: "b" } as const`, where the program needs it (`crate::body::kept_literals`); else
    /// `None`, and the literal is noted as one that could have it.
    pub(crate) fn kept_literal(&mut self, e: &ast::Expr) -> Option<TyId> {
        let e = strip_parens(e);
        if !super::widening_consts::plain_lit(e) {
            return None;
        }
        let v = self.cx.lit_value_of(&literal_of(e)?, e.span)?;
        if self.cx.keeps_literals(e.span) {
            return Some(self.cx.lit_type(v));
        }
        self.cx.note_kept_candidate(e.span, vec![v]);
        None
    }

    /// The value of `"c" as const` when it keeps its literal type in this round.
    pub(super) fn kept_tag(&mut self, e: &ast::Expr) -> Option<hir::LitValue> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(e).kind else {
            return None;
        };
        let lit = strip_parens(expr);
        let kept = is_as_const(ty) && self.cx.keeps_literals(lit.span);
        self.cx
            .lit_value_of(&literal_of(lit).filter(|_| kept)?, lit.span)
    }

    /// The union of the literal types `tys`.
    pub(super) fn join_kept(&mut self, tys: &[TyId], span: Span) -> TyId {
        match tys {
            [t, rest @ ..] if rest.iter().all(|r| r == t) => *t,
            _ => self.cx.union_of(tys, false, span),
        }
    }

    /// The literal type of `"x" as const`, `1 as const` or `true as const`.
    fn as_const_type(&mut self, e: &ast::Expr) -> Option<TyId> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(e).kind else {
            return None;
        };
        if !is_as_const(ty) {
            return None;
        }
        let expr = strip_parens(expr);
        let v = self.cx.lit_value_of(&literal_of(expr)?, e.span)?;
        Some(self.cx.lit_type(v))
    }
}

/// May `e` have a literal type that does not widen? Not what is certain without a check (a
/// plain literal, an object), so an array of those is checked as ever.
pub(super) fn may_keep(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &e.kind {
        E::Paren(x) | E::NonNull(x) | E::Await(x) => may_keep(x),
        E::Cast { expr, ty } if is_as_const(ty) => {
            let x = strip_parens(expr);
            super::widening_consts::plain_lit(x)
        }
        E::Cond { then, els, .. } => may_keep(then) && may_keep(els),
        E::Cast { .. } | E::Ident(_) | E::Member { .. } | E::Index { .. } | E::Call { .. } => true,
        _ => false,
    }
}
