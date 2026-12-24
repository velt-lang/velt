//! Array literals with no type from context whose elements have different types: an array of
//! their union, as TypeScript infers it (`[1, "a"]` is a `(number | string)[]`).

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::ops::untyped;
use crate::body::narrow::nothing_word;
use crate::body::recheck::Mark;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

/// The element an array literal with no type from context takes its type from: the first that
/// is neither an untyped number (`1`) nor `null` / `undefined`, else the first that is not
/// `null` / `undefined`.
pub(super) fn first_typed_elem(elems: &[ast::Expr]) -> usize {
    let plain = |e: &ast::Expr| nothing_word(e).is_none();
    (elems.iter().position(|e| plain(e) && !untyped(e)))
        .or_else(|| elems.iter().position(plain))
        .unwrap_or(0)
}

/// The nothings written as `null` / `undefined` elements of an array literal.
fn literal_nothings(elems: &[ast::Expr]) -> Option<Nothing> {
    let word = |w| match w {
        "null" => Nothing::Null,
        _ => Nothing::Undefined,
    };
    (elems.iter().filter_map(nothing_word).map(word)).reduce(Nothing::join)
}

/// Is `e` one of `c ? a : b`, `a && b`, `a || b` and `a ?? b`, whose type its operands give?
fn is_conditional(e: &ast::Expr) -> bool {
    use ast::BinaryOp as B;
    match &strip_parens(e).kind {
        ast::ExprKind::Cond { .. } => true,
        ast::ExprKind::Binary { op, .. } => matches!(op, B::And | B::Or | B::Nullish),
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// An array literal with no type from context whose elements are typed `elem` (from the
    /// first one): when some element does not convert to it (`[1, "a"]`, `[a, d]` of a
    /// `number | undefined` and a `string | null`), an array of the union of the elements'
    /// types, as TypeScript infers it. Elements checked so far are in `out`. A literal that
    /// `partial`, the element type expected while a call infers it (`T | false`), has as a member
    /// is that member, not widened (`[false, 1]` gives `false | number`).
    pub(super) fn mixed_array(
        &mut self,
        elems: &[ast::Expr],
        mut out: Vec<Option<hir::Expr>>,
        (elem, partial): (TyId, Option<TyId>),
        span: Span,
    ) -> hir::Expr {
        let mut before = vec![];
        let mut hs = vec![];
        let mut tys = vec![];
        let mut mixed = false;
        let mut kept = Some(vec![]);
        let others = !elems.iter().all(super::is_object_literal);
        for (i, e) in elems.iter().enumerate() {
            let member = partial.and_then(|r| self.literal_member(r, e));
            let h = match (out[i].take(), member) {
                // Checked before without the member (`nullable_elem`): a literal, checked again.
                (Some(h), Some(m)) if h.ty != m => self.expr(e, Some(m), Want::Move),
                (Some(h), _) => h,
                (None, Some(m)) => self.expr(e, Some(m), Want::Move),
                (None, None) => self.beside_f32s(&before, |s| s.mixed_elem(e, elem, others)),
            };
            before.extend(self.f32_places(&h));
            // An `f32` beside a number is one (`number_beside_f32`).
            let beside = self.is_f32(h.ty) && elem == self.cx.ty.f64;
            let h = match beside && self.joins_elements(span) {
                true => self.coerce(h, elem),
                false => h,
            };
            kept = self.kept_beside(kept, e, h.ty);
            tys.push(match member {
                Some(m) if h.ty == m => m,
                _ => self.cx.widened(h.ty),
            });
            let own = self.own_object(e, h.ty, elem);
            mixed |= own;
            // Converted once the type is known: with elements of several types this is an `any[]`.
            if own || self.is_any(h.ty) {
                hs.push(h);
                continue;
            }
            match self.try_coerce(h, elem) {
                Ok(h) => hs.push(h),
                Err(h) => {
                    mixed |= !self.cx.ty.has_error(h.ty);
                    hs.push(h);
                }
            }
        }
        self.note_kept(kept, span);
        if mixed {
            let mut others: Vec<TyId> = vec![];
            for &t in &tys {
                // A long table has few types; past these none is looked for.
                if others.len() < 16 && !others.contains(&t) {
                    others.push(t);
                }
            }
            for h in &hs {
                if self.may_hold_f32(h.ty) {
                    others.iter().for_each(|&u| self.join_as_number(h, u));
                }
            }
        }
        let elem = if mixed {
            let u = match self.join_kept_rows(elems, &tys, span) {
                Some(row) => row,
                None => self.cx.union_of(&tys, false, span),
            };
            hs = hs.into_iter().map(|h| self.coerce(h, u)).collect();
            u
        } else {
            hs = (hs.into_iter())
                .map(|h| self.elem_from_any(h, elem))
                .collect();
            elem
        };
        let ty = self.cx.ty.array(elem);
        self.mk(H::ArrayLit(hs), ty, span)
    }

    /// The element type of an array literal with no type from context whose first typed element
    /// (or a spread array) is one of `elem`: `number` where that is an `f32` and another element
    /// a number (`number_reads`). The elements that are no literals are checked for it into
    /// `out`; a literal then takes the type found (`[x, 0.1, n]` has the number 0.1).
    pub(super) fn number_beside_f32(
        &mut self,
        elems: &[ast::Expr],
        out: &mut [Option<hir::Expr>],
        elem: TyId,
        span: Span,
    ) -> TyId {
        let core = self.cx.ty.core(elem).unwrap_or(elem);
        if !self.is_f32(core) {
            return elem;
        }
        let f64_ = self.cx.ty.f64;
        let mut number = false;
        for (e, slot) in elems.iter().zip(out) {
            if super::ops::untyped(e)
                || nothing_word(e).is_some()
                || matches!(e.kind, ast::ExprKind::Spread(_))
            {
                continue;
            }
            let h = match slot.take() {
                Some(h) => h,
                None => self.mixed_elem(e, elem, true),
            };
            number |= self.cx.ty.core(h.ty).unwrap_or(h.ty) == f64_;
            *slot = Some(h);
        }
        match (
            number && self.joins_elements(span),
            self.cx.ty.nothing_of(elem),
        ) {
            (false, _) => elem,
            (true, None) => f64_,
            (true, Some(n)) => self.cx.ty.option_of(f64_, n),
        }
    }

    /// The element type `t` (from the first typed element) of an array literal with no type
    /// from context, made to allow the `null` and `undefined` its elements write: `[1, null]`
    /// is a `(number | null)[]`, `["u", undefined]` a `(string | undefined)[]`.
    pub(super) fn with_literal_nothings(&mut self, elems: &[ast::Expr], t: TyId) -> TyId {
        let Some(n) = literal_nothings(elems) else {
            return t;
        };
        let ty = &self.cx.ty;
        if ty.is_bottom(t) || ty.has_error(t) || self.cx.dynamic(t).is_some() {
            return t;
        }
        match (ty.nothing_of(t), ty.core(t)) {
            (Some(m), Some(core)) if m.join(n) != m => self.cx.ty.option_of(core, m.join(n)),
            (Some(_), _) => t,
            (None, _) => self.cx.ty.option_of(t, n),
        }
    }

    /// The type of an array literal of only `null` and `undefined` elements with no type from
    /// context: `null`, `undefined`, or `null | undefined` (`[null, undefined]`).
    pub(super) fn all_nothings_ty(&mut self, elems: &[ast::Expr]) -> Option<TyId> {
        if !elems.iter().all(|e| nothing_word(e).is_some()) {
            return None;
        }
        let n = literal_nothings(elems)?;
        let never = self.cx.ty.never;
        Some(self.cx.ty.option_of(never, n))
    }

    /// `[null, undefined]`-like literal of element type `t` (`all_nothings_ty`).
    pub(super) fn nothings_array(&mut self, elems: &[ast::Expr], t: TyId, span: Span) -> hir::Expr {
        let hs = elems
            .iter()
            .map(|e| self.expr_coerce(e, t, Want::Move))
            .collect();
        let ty = self.cx.ty.array(t);
        self.mk(H::ArrayLit(hs), ty, span)
    }

    /// An element of an array literal with no type from context, checked against the type
    /// `elem` the first one gave. A nested array literal, or a conditional, that does not fit it
    /// is checked alone, so that it keeps its own type for the union (`[[1], ["a"]]` is a
    /// `(number[] | string[])[]`, `["x", on && "y"]` a `(string | boolean)[]`, #5619).
    /// `beside`: the array has elements that are no object literals.
    pub(super) fn mixed_elem(&mut self, e: &ast::Expr, elem: TyId, beside: bool) -> hir::Expr {
        let nested = matches!(&e.kind, ast::ExprKind::Array(xs) if !xs.is_empty())
            || matches!(e.kind, ast::ExprKind::NumArray(_))
            || is_conditional(e);
        // An array of nothing but object literals joins them all (`differing_objects.rs`).
        let nested = nested
            || match &strip_parens(e).kind {
                ast::ExprKind::Object(props) => beside && !self.surely_fits(props, elem),
                _ => false,
            };
        // What a spread adds that `elem` lacks would be left out of an `elem` without an error.
        let spreads = self.spreads_more(e, elem);
        let nested = nested || spreads;
        // `elem` is only what the first element suggests: a narrowed module variable or field
        // that a call may have cleared is read as it is (`checked_copies`); a copy of an element
        // is what its test left, as the first is.
        if !nested && self.as_is_source(e) && !self.names_element_copy(e) {
            return self.as_is_expr(e, Some(elem), Want::Move);
        }
        if !nested {
            return self.expr(e, Some(elem), Want::Move);
        }
        // Where a `boolean` is expected, `on && "y"` is a condition, whose value would be `true`.
        let condition =
            is_conditional(e) && self.cx.ty.core(elem).unwrap_or(elem) == self.cx.ty.bool_;
        // One that did not fit before doesn't now, when a literal around it is checked again:
        // each level would double the time.
        let alone = condition || spreads || self.checked_alone.contains(&(e.span, elem));
        if !alone {
            let mark = Mark::here(self.cx);
            let frames = self.trial_frames();
            let h = self.expr(e, Some(elem), Want::Move);
            if !mark.own_failed(self.cx) {
                return h;
            }
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
            self.checked_alone.insert((e.span, elem));
        }
        self.expr(e, None, Want::Move)
    }

    /// Is `e` an object literal with a spread of an object that has a field `elem` has none of?
    fn spreads_more(&mut self, e: &ast::Expr, elem: TyId) -> bool {
        let ast::ExprKind::Object(props) = &strip_parens(e).kind else {
            return false;
        };
        let known = self.known_fields(elem);
        props.iter().any(|p| {
            let ast::ObjectProp::Spread(x) = p else {
                return false;
            };
            let Some(t) = self.remembered_type(x) else {
                return false;
            };
            let t = self.cx.ty.core(t).unwrap_or(t);
            let own = self.field_names(t).unwrap_or_default();
            !own.is_empty() && !known.iter().any(|k| own.iter().all(|f| k.contains(f)))
        })
    }

    /// The names of the fields of each member of `t`, a union or one type.
    fn known_fields(&mut self, t: TyId) -> Vec<Vec<String>> {
        let core = self.cx.ty.core(t).unwrap_or(t);
        let members = self.cx.union_members(core).unwrap_or_else(|| vec![core]);
        let names = members.into_iter().map(|m| self.field_names(m));
        names.map(Option::unwrap_or_default).collect()
    }

    /// Is an object literal of `props` surely an `elem`, as its syntax tells: every field of it, each
    /// a number, string or boolean as the field is? The trial of `mixed_elem` copies the function's
    /// frame: made for each row of a table, the time would grow with the square of their number.
    fn surely_fits(&mut self, props: &[ast::ObjectProp], elem: TyId) -> bool {
        let elem = self.cx.ty.core(elem).unwrap_or(elem);
        let fields = self.field_names(elem).map(|f| f.len());
        fields == Some(props.len())
            && props.iter().all(|p| {
                let ast::ObjectProp::KeyValue(k, v) = p else {
                    return false;
                };
                let ty = self.field_of(elem, &k.name).map(|(_, t)| t);
                let ty = ty.map(|t| self.cx.ty.core(t).unwrap_or(t));
                match &strip_parens(v).kind {
                    ast::ExprKind::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. }) => {
                        ty == Some(self.cx.ty.f64)
                    }
                    ast::ExprKind::Lit(ast::Lit::Str(_)) => ty == Some(self.cx.ty.str_),
                    ast::ExprKind::Lit(ast::Lit::Bool(_)) => ty == Some(self.cx.ty.bool_),
                    _ => false,
                }
            })
    }

    /// Is element `e`, checked as a `t`, an object literal with a field that element type `elem`
    /// has none of (`mixed_elem`)? It converts to that type only as a copy without the field, which
    /// is the object's in JavaScript: it is one of the union.
    fn own_object(&mut self, e: &ast::Expr, t: TyId, elem: TyId) -> bool {
        let literal = matches!(strip_parens(e).kind, ast::ExprKind::Object(_));
        if !literal || self.cx.ty.has_error(t) || self.cx.dynamic(elem).is_some() {
            return false;
        }
        let Some(own) = self.field_names(t) else {
            return false;
        };
        let known = self.known_fields(elem);
        let own = !(known.iter()).any(|k| own.iter().all(|f| k.contains(f)));
        self.object_elems.own += u32::from(own);
        own
    }

    /// The element type of `[...xs, a, b]` with no type from context, `elem` from the spread
    /// arrays: the union with the plain elements' types when one does not convert to it
    /// (`[...m, true]` of an `(number | string)[]` is an `(number | string | boolean)[]`). The
    /// plain elements are checked into `plain`.
    pub(super) fn spread_plain_union(
        &mut self,
        elems: &[ast::Expr],
        plain: &mut [Option<hir::Expr>],
        elem: TyId,
        span: Span,
    ) -> TyId {
        let elem = self.number_beside_f32(elems, plain, elem, span);
        let elem = self.with_literal_nothings(elems, elem);
        let mut tys = vec![elem];
        // Promises join (`[...ps, Promise.reject(e)]`, `promise_array`); a `Promise<never>`
        // types no other element.
        let promises = self.promise_elems(elem);
        let mut joined = promises.then_some(elem);
        // `[...dirs, "up" as const]` may keep its literal types (`kept_elems`).
        let keeps = self.cx.keeps_literals(span);
        let mut kept = Some(vec![]);
        for (i, e) in elems.iter().enumerate() {
            if matches!(e.kind, ast::ExprKind::Spread(_)) {
                continue;
            }
            let checked = plain[i].take();
            let (h, t) = match promises && nothing_word(e).is_none() {
                _ if checked.is_some() => (checked.unwrap_or_else(|| self.error_expr(span)), None),
                true if self.never_valued(elem) => (self.expr(e, None, Want::Move), None),
                _ if keeps => self.kept_elem(e, Some(elem)),
                _ => (self.mixed_elem(e, elem, true), None),
            };
            kept = self.kept_beside(kept, e, h.ty);
            let t = t.unwrap_or_else(|| self.cx.widened(h.ty));
            if promises && nothing_word(e).is_none() {
                joined = joined.and_then(|j| self.join_promises(j, t));
            }
            let own = self.own_object(e, t, elem);
            if !self.cx.ty.has_error(t) && (own || !self.converts_to(t, elem)) {
                tys.push(t);
            }
            plain[i] = Some(h);
        }
        if let Some(j) = joined {
            return j;
        }
        self.note_kept(kept, span);
        tys.extend(self.cx.kept_literals_with(span));
        if tys.len() == 1 {
            return elem;
        }
        self.cx.union_of(&tys, false, span)
    }

    /// Is `elem` a function type (or one that may be `null`)? Elements of such an array are
    /// adapted to it as they are checked, so they keep the plain path.
    pub(super) fn is_fn_elem(&self, elem: TyId) -> bool {
        let t = self.cx.ty.core(elem).unwrap_or(elem);
        matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. })
    }
}
