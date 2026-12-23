//! The element type of an array literal with no type from context whose elements all have
//! literal types that TypeScript does not widen (#5562, `crate::kept_literals`): their union.
//! `"x" as const` is such an element, and so is a value whose declared type is a literal type or
//! a union of them (`[v.kind]`). One plain literal (`"x"`), or a `const` declared from one
//! (`widening_consts`), widens the whole array: `["ltr" as const, "rtl"]` is a `string[]`.

use velt_common::Span;
use velt_syntax::ast;

use super::member::is_as_const;
use super::object_builtins::strip_parens;
use crate::body::narrow::{literal_of, nothing_word};
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};
use crate::kept_literals::Held;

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
        let may = |e: &ast::Expr| nothing_word(e).is_some() || may_keep(e);
        if !elems.iter().all(may) || self.cx.kept_literals_widened(span) {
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
        self.cx.note_kept_literals(span, u);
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
            _ if hint.is_some() && self.as_is_source(e) => self.as_is_expr(e, hint, Want::Move),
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
            rows.push((strip_parens(e).span, xs, self.cx.ty.array_elem(t)?));
        }
        let parts: Vec<TyId> = rows.iter().map(|r| r.2).collect();
        let wide = self.cx.widened(*parts.first()?);
        let literals = parts.iter().all(|&p| self.cx.widened(p) == wide);
        if literals && parts.contains(&wide) {
            // `[[v.kind], ["none"]]`: plain strings in one row make it a `string[][]`.
            return Some(self.cx.ty.array(wide));
        }
        let elem = if literals {
            let u = self.join_kept(&parts, span);
            for (at, ..) in &rows {
                self.cx.note_kept_literals(*at, u);
            }
            u
        } else {
            let inner: Vec<ast::Expr> = rows.iter().flat_map(|r| r.1.iter().cloned()).collect();
            let tys: Vec<TyId> = (rows.iter())
                .flat_map(|r| std::iter::repeat_n(r.2, r.1.len()))
                .collect();
            self.join_kept_rows(&inner, &tys, span)?
        };
        Some(self.cx.ty.array(elem))
    }

    /// An element of an array literal expected to be a `row` does not convert to its element
    /// type: `row` may be the type of another literal (`c ? [v.kind] : ["none"]`), which then
    /// is too narrow.
    pub(super) fn note_kept_row(&mut self, row: TyId) {
        let wide = (self.cx.ty.array_elem(row)).map(|e| self.cx.widened(e));
        if let Some(w) = wide {
            let found = self.cx.ty.array(w);
            self.cx.note_kept_mismatch(row, found, None);
        }
    }

    /// The union of the literal types `tys`.
    pub(super) fn join_kept(&mut self, tys: &[TyId], span: Span) -> TyId {
        match tys {
            [t, rest @ ..] if rest.iter().all(|r| r == t) => *t,
            _ => self.cx.union_of(tys, false, span),
        }
    }

    /// `h` converts to `exp`, which may be an `any` or hold one (`Ctx::note_kept_dynamic`).
    pub(super) fn note_kept_any(&mut self, h: &hir::Expr, exp: TyId) {
        if h.ty != exp && self.cx.keeps_literals() {
            let value = self.kept_value(h);
            self.cx.note_kept_dynamic(h.ty, exp, value);
        }
    }

    /// `h` made an `any` that is only read (printed): an array literal in it keeps its literal
    /// types, as nothing is written to it (`Ctx::note_kept_dynamic`).
    pub(super) fn coerce_read(&mut self, h: hir::Expr, any: TyId) -> hir::Expr {
        let outer = self.cx.kept_literals_only_read(true);
        let h = self.coerce(h, any);
        self.cx.kept_literals_only_read(outer);
        h
    }

    /// Where `h` is written, and where the variable that it is, is declared.
    pub(super) fn kept_value(&self, h: &hir::Expr) -> Held {
        let decl = match &h.kind {
            hir::ExprKind::Local(l, _) => Some(self.decl_span(*l)),
            hir::ExprKind::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(crate::defs::DefInfo::Global(g)) => Some(g.span),
                _ => None,
            },
            _ => None,
        };
        Held { at: h.span, decl }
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
