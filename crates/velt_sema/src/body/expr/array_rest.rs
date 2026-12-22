//! Values of a tuple type with an array rest (`t: readonly [X, ...T[]]`, #4885;
//! `crate::array_rest`), which are read-only arrays of the union `U` of `X` and `T`.
//!
//! - **Read by position** (`t[0]`, `const [x, ...ts] = t`): the array's element, with a test that
//!   it is an `X` (a `T` past the types by position), as `u as X` makes. The type alone can't be
//!   trusted: a cast takes `readonly` off an array this is a view of, and generic code (`x as T`,
//!   an `any` made from a `T`) knows no positions. `...ts` is a new `T[]`, as in JavaScript.
//! - **Made from** an array literal, each element checked against the type at its position and
//!   converted to it before it becomes a `U` (so the array holds the member of `U` the read
//!   tests for); from an existing tuple, or another tuple with an array rest, a view of it, as
//!   where a read-only array is expected (`tuple_to_array.rs`). An array is refused: it may have
//!   fewer elements.
//! - **Converts to** read-only arrays. Not to or from an `any` or `unknown`, which says nothing
//!   of the positions.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::readonly_array_cast::ReadonlyCast;
use super::union_coerce::outer_mode;
use crate::array_rest::ArrayRest;
use crate::body::places::set_place_mode;
use crate::body::{FnCx, Want};
use crate::ctx::Ctx;
use crate::hir::{self, ExprKind as H, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// `t[k]` with a literal `k` on a tuple with an array rest: the element as the type at its
    /// position (module docs). `Err(obj)` for another value or index, read as an array's.
    pub(super) fn array_rest_index(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((at, _)) = self.array_rest_position(obj.ty, index) else {
            return Err(obj);
        };
        let elem = self.cx.ty.array_elem(obj.ty).expect("ICE: an array rest");
        if at == elem {
            return Err(obj);
        }
        let of = obj.ty;
        let read = self.array_index(obj, elem, index, want, span);
        Ok(self.element_at(read, of, at))
    }

    /// The type of `t[index]` with a literal `index` on a tuple type `t` with an array rest,
    /// and whether it is one of the types by position (an element every value has).
    pub(super) fn array_rest_position(&self, t: TyId, index: &ast::Expr) -> Option<(TyId, bool)> {
        let ast::ExprKind::Lit(ast::Lit::Int { value, .. }) = &index.kind else {
            return None;
        };
        let parts = self.cx.ty.array_rest_of(t)?;
        // A literal past `usize` is past the fixed elements too: no truncation to a small one.
        let k = usize::try_from(*value).unwrap_or(usize::MAX);
        Some((Ctx::array_rest_at(parts, k), k < parts.0.len()))
    }

    /// `read`, an element of a value of type `of` (a tuple with an array rest), as the type `at`
    /// its position has, with the test (module docs).
    pub(super) fn element_at(&mut self, read: hir::Expr, of: TyId, at: TyId) -> hir::Expr {
        if read.ty == at || self.cx.ty.has_error(read.ty) {
            return read;
        }
        let (elem, span) = (read.ty, read.span);
        let read = match self.element_place(read, at) {
            Ok(h) => return h,
            Err(h) => h,
        };
        self.tested_as(read, at, span).unwrap_or_else(|_| {
            let shown = self.cx.display(of);
            let (p, e) = (self.cx.display(at), self.cx.display(elem));
            self.cx.error(
                Diagnostic::error(
                    format!("reading this element of `{shown}` as `{p}` is not supported yet (#4885)"),
                    span,
                )
                .with_note(format!("the elements are `{e}` values, which have no checked conversion to `{p}`; read it by a variable index, which gives a `{e}`")),
            );
            self.error_expr(span)
        })
    }

    /// May a value of type `at` be in an array of `members` as another of them? A record or an
    /// array that is a view of one of another type (a `Record<string, number>` as a
    /// `Record<string, unknown>`) is in the `any` of the conversion as the one it views.
    fn held_as_viewed(&mut self, at: TyId, members: &[TyId]) -> bool {
        // An interface value is the object it holds, which another member may be.
        let iface = matches!(self.cx.ty.kind(at), TyKind::Dyn(..));
        let record = self.record_args(at).is_some();
        let array = self.cx.ty.array_elem(at).is_some();
        members.iter().any(|&m| {
            // Any object may implement the interface (a `number[]` is an `Iterable<number>` and a
            // `readonly (number | string)[]`); its value is a reference, so no write is lost.
            if iface {
                return m != at && self.cx.is_object_ty(m);
            }
            let alike = (record && self.record_args(m).is_some())
                || (array && self.cx.ty.array_elem(m).is_some());
            m != at && alike && self.passed_converts(m, at, Span::DUMMY)
        })
    }

    /// The element `h` as the type `at` its position has, tested.
    fn tested_as(&mut self, h: hir::Expr, at: TyId, span: Span) -> Result<hir::Expr, hir::Expr> {
        let core = self.cx.ty.core(h.ty).unwrap_or(h.ty);
        let members = self.cx.union_members(core).unwrap_or_default();
        let h = match self.held_as_viewed(at, &members) {
            true => match self.assert_value(h, at, span) {
                Ok(h) => return Ok(h),
                Err(h) => h,
            },
            false => h,
        };
        // The member itself first: a conversion would copy the fields of an `{ a; b }` into an
        // `{ a }`, where the element is one already.
        let h = match self.narrowing_assertion(h, at, span) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // `string | undefined` as `"a" | "b"`: first that there is one.
        let h = match (self.cx.ty.nothing_of(h.ty), self.cx.ty.nothing_of(at)) {
            (Some(n), None) => {
                let msg = format!(
                    "TypeError: type assertion failed: the value is {}",
                    n.word()
                );
                self.checked_present(h, &msg, None, false, span)
            }
            _ => h,
        };
        // A subclass's position in an array of its base class (`elements_union`).
        let h = match self.base_class_value_cast(h, at, span) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        self.assert_value(h, at, span)
    }

    /// The array element `read`, a place, as its member `at`: that member's place, so a write
    /// into it (`t[0].n = 1`) reaches the element, where a tested value may be a copy. The
    /// place tests the member at each use (velt_vir `check_narrowed_variant`). `Err(read)` for
    /// another value, and for a type that is not one member (with a value of its own).
    fn element_place(&mut self, read: hir::Expr, at: TyId) -> Result<hir::Expr, hir::Expr> {
        let Some(mode) = outer_mode(&read).filter(|_| matches!(read.kind, H::Index { .. })) else {
            return Err(read);
        };
        let core = self.cx.ty.core(read.ty).unwrap_or(read.ty);
        let members = self.cx.union_members(core).unwrap_or_default();
        let variant = members.iter().position(|&m| m == at);
        if (variant.is_none() && core != at)
            || self.cx.lit_value(at).is_some()
            || self.held_as_viewed(at, &members)
        {
            return Err(read);
        }
        let span = read.span;
        let mode = match self.cx.is_copy(at) && mode != UseMode::BorrowMut {
            true => UseMode::Copy,
            false => mode,
        };
        let mut h = read;
        if h.ty != core {
            h = self.unwrap_present(h, mode, span);
        }
        if let Some(variant) = variant {
            let kind = H::UnwrapVariant {
                expr: Box::new(h),
                variant: variant as u32,
                mode,
            };
            h = self.mk(kind, at, span);
        }
        set_place_mode(&mut h, mode);
        Ok(h)
    }

    /// The place `obj[index]` an assignment writes; on a tuple with an array rest, whose elements
    /// are read through a conversion, TypeScript's error for a read-only one.
    pub(super) fn written_element(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        if self.cx.ty.array_rest_of(obj.ty).is_none() {
            return self.index_of(obj, index, Want::BorrowMut, span);
        }
        let shown = self.cx.display(obj.ty);
        self.expr(index, None, Want::Borrow);
        self.cx.error(
            Diagnostic::error(
                format!("cannot assign to an element of the read-only tuple `{shown}` (TypeScript's TS2540, TS2542)"),
                span,
            )
            .with_note("copy its elements into an array you may change (`[...t]`)"),
        );
        self.error_expr(span)
    }

    /// The `T[]` that `...rest` takes of `tmp.slice(from)` (`slice`), `tmp` a tuple of type `ty`
    /// with an array rest: the new array's elements as `T`s. `None` (reported) when `rest`
    /// starts before the types by position end: TypeScript's type for it, `[Y, ...T[]]`, is a
    /// mutable tuple with an array rest.
    pub(crate) fn array_rest_tail(
        &mut self,
        ty: TyId,
        from: usize,
        slice: &ast::Expr,
    ) -> Option<hir::Expr> {
        let (fixed, rest) = self.cx.ty.array_rest_of(ty)?.clone();
        let span = slice.span;
        if from < fixed.len() {
            let shown = self.cx.display(ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`...` here takes elements of `{shown}` that have types of their own, which is not supported yet (#4885)"),
                    span,
                )
                .with_note(match fixed.len() {
                    1 => "name the first element before the `...`, or copy them into an array (`[...t]`)".into(),
                    n => format!("name the first {n} elements before the `...`, or copy them into an array (`[...t]`)"),
                }),
            );
            return None;
        }
        let h = self.expr(slice, None, Want::Move);
        let arr = self.cx.ty.array(rest);
        if h.ty == arr {
            return Some(h);
        }
        let mut converts = true;
        let out = self.converted_array(h, arr, None, &mut |cx, e| {
            let span = e.span;
            cx.tested_as(e, rest, span).unwrap_or_else(|_| {
                converts = false;
                cx.error_expr(span)
            })
        });
        if !converts {
            let (shown, r) = (self.cx.display(ty), self.cx.display(rest));
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "taking the rest of `{shown}` as `{r}` values is not supported yet (#4885)"
                    ),
                    span,
                )
                .with_note("copy the elements into an array (`[...t]`), and test each"),
            );
        }
        Some(out)
    }

    /// The array literal `elems` where the tuple type `ty` with an array rest is expected, each
    /// element checked against the type at its position. `None` for another type.
    pub(super) fn array_rest_lit(
        &mut self,
        elems: &[ast::Expr],
        ty: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let parts = self.cx.ty.array_rest_of(ty)?.clone();
        let elem = self.cx.ty.array_elem(ty)?;
        let spread = |e: &ast::Expr| matches!(e.kind, ast::ExprKind::Spread(_));
        let lead = elems.iter().position(spread).unwrap_or(elems.len());
        if lead < parts.0.len() {
            let shown = self.cx.display(ty);
            let mut d = Diagnostic::error(
                format!(
                    "expected at least {} for `{shown}`, found {lead}",
                    elements(parts.0.len())
                ),
                span,
            );
            if lead < elems.len() {
                d = d.with_note("the elements of a spread don't fill positions with types of their own yet (#4885): write those before it, e.g. `[t[0], ...others]`");
            }
            self.cx.error(d);
            self.check_args_loose(&elems[..lead]);
            return Some(self.error_expr(span));
        }
        let mut values = vec![];
        for (k, e) in elems[..lead].iter().enumerate() {
            let h = self.expr_coerce(e, Ctx::array_rest_at(&parts, k), Want::Move);
            values.push(self.coerce(h, elem));
        }
        let arr = self.cx.ty.array(elem);
        let mut out = match lead == elems.len() {
            true => self.mk(H::ArrayLit(values), arr, span),
            false => {
                let tail = self.spread_array(&elems[lead..], Some(parts.1), span);
                if self.cx.ty.array_elem(tail.ty).is_none() {
                    return Some(self.error_expr(span));
                }
                let lead = self.mk(H::ArrayLit(values), arr, span);
                self.converted_array(tail, arr, Some(lead), &mut |cx, e| cx.coerce(e, elem))
            }
        };
        out.ty = ty; // The twin of `arr`, erased before lowering.
        Some(out)
    }

    /// `h` where the tuple type `to` with an array rest is expected, as `to`'s array type
    /// (module docs).
    pub(super) fn as_array_rest(&mut self, h: hir::Expr, to: TyId) -> ReadonlyCast {
        // The side of `m.get(k)!` that stops gives no value (`never`).
        let none = self.cx.ty.is_bottom(h.ty) || self.cx.ty.has_error(h.ty);
        // One that may be `null` converts its payload (`Row | null` as `Row | null | undefined`).
        let optional = matches!(self.cx.ty.kind(h.ty), TyKind::Option(..));
        if none || optional || self.cx.dynamic(h.ty).is_some() {
            return ReadonlyCast::Other(h);
        }
        let found = h.ty;
        match self.converted_array_rest(h, to) {
            Ok(c) => ReadonlyCast::Done(c),
            Err(mut h) => {
                h.ty = found;
                ReadonlyCast::Refused(h)
            }
        }
    }

    fn converted_array_rest(&mut self, mut h: hir::Expr, to: TyId) -> Result<hir::Expr, hir::Expr> {
        let parts = self.cx.ty.array_rest_of(to).expect("ICE: an array rest");
        let parts = parts.clone();
        let elem = self.cx.ty.array_elem(to).expect("ICE: an array rest");
        let wide = self.cx.ty.array(elem);
        // The types by position of `h`, and the one past them when it has an array rest.
        let from = match (
            self.cx.ty.array_rest_of(h.ty).cloned(),
            self.cx.ty.kind(h.ty),
        ) {
            (Some((mut fixed, rest)), _) => {
                // One past `to`'s own, too.
                let n = fixed.len().max(parts.0.len()) + 1;
                if fixed.len() < parts.0.len() {
                    return Err(h);
                }
                fixed.resize(n, rest);
                h.ty = self.cx.ty.mutable_twin(h.ty);
                if self.cx.readonly_widens_all(&fixed, &parts) {
                    h.ty = wide;
                    return Ok(h);
                }
                fixed
            }
            (None, TyKind::Tuple(xs)) => xs.clone(),
            _ => return Err(h),
        };
        let fits = from.len() >= parts.0.len()
            && (from.iter().enumerate()).all(|(k, &x)| {
                let at = Ctx::array_rest_at(&parts, k);
                self.tuple_element_fits(x, at)
            });
        if !fits || self.cx.holds_lock(h.ty) || self.unread_in(&from, elem).is_some() {
            return Err(h);
        }
        self.viewed_tuple(h, wide)
    }

    /// Reports a conversion between a tuple with an array rest and a dynamic type (`exp` or
    /// `h`'s; also inside another type, `{ t: readonly [X, ...T[]] }`). `false` for others.
    pub(super) fn reject_array_rest_dynamic(&mut self, h: &hir::Expr, exp: TyId) -> bool {
        let holds = |cx: &mut Self, t: TyId| cx.cx.holds_array_rest(t, 0);
        if self.cx.ty.array_rests.is_empty() || !(holds(self, h.ty) || holds(self, exp)) {
            return false;
        }
        let (from, to) = (self.cx.display(h.ty), self.cx.display(exp));
        self.cx.error(
            Diagnostic::error(
                format!("converting `{from}` to `{to}` is not supported yet: it has a tuple type with an array rest (#4885)"),
                h.span,
            )
            .with_note("the types by position would not be checked; convert to or from a read-only array (`readonly U[]`) instead"),
        );
        true
    }

    /// Reports `found` where the tuple type `expected` with an array rest is expected, or
    /// nothing (`false`) for another type.
    pub(super) fn array_rest_error(&mut self, expected: TyId, found: &hir::Expr) -> bool {
        let core = self.cx.ty.core(expected).unwrap_or(expected);
        let Some((fixed, rest)) = self.cx.ty.array_rest_of(core).cloned() else {
            return self.array_rest_inside_error(expected, found);
        };
        if let TyKind::Tuple(xs) = self.cx.ty.kind(found.ty).clone() {
            let parts = (fixed.clone(), rest);
            let want: Vec<TyId> = (0..xs.len())
                .map(|k| Ctx::array_rest_at(&parts, k))
                .collect();
            if let Some(off) = self.never_call_element(&xs, &want) {
                self.never_call_element_error(expected, found, off);
                return true;
            }
        }
        let (e, f) = (self.cx.display(core), self.cx.display(found.ty));
        let mut d = Diagnostic::error(
            format!("mismatched types: expected `{e}`, found `{f}`"),
            found.span,
        );
        let array = match self.cx.ty.array_rest_of(found.ty) {
            Some((have, _)) => have.len() < fixed.len(),
            None => matches!(self.cx.ty.kind(found.ty), TyKind::Array(_)),
        };
        let from = match (
            self.cx.ty.kind(found.ty),
            self.cx.ty.array_rest_of(found.ty).cloned(),
        ) {
            (TyKind::Tuple(xs), _) => Some(xs.clone()),
            (_, Some((mut have, more))) if !array => {
                have.push(more);
                Some(have)
            }
            _ => None,
        };
        if array {
            d = d.with_note(format!(
                "the array may have fewer than {} (TypeScript's TS2322); build the tuple from its parts (`[first, ...others]`)",
                elements(fixed.len())
            ));
        } else if let Some(xs) = from {
            let elem = self.cx.ty.array_elem(core).expect("ICE: an array rest");
            if xs.len() < fixed.len() {
                let (n, m) = (elements(xs.len()), fixed.len());
                d = d.with_note(format!("the tuple has {n}, and at least {m} are needed"));
            } else if let Some(why) = self.unread_in(&xs, elem) {
                d = d.with_note(format!("a tuple {why} has no array view yet; write its elements in a literal (`[t[0], t[1]]`)"));
            } else {
                // The first element that doesn't fit its position.
                let parts = (fixed, rest);
                let off = (xs.iter().enumerate())
                    .map(|(k, &x)| (k, x, Ctx::array_rest_at(&parts, k)))
                    .find(|&(_, x, at)| !self.tuple_element_fits(x, at));
                if let Some((k, x, at)) = off {
                    let (x, at) = (self.cx.display(x), self.cx.display(at));
                    d = d.with_note(format!("element {k} is `{x}`, where `{at}` is expected"));
                }
            }
        }
        self.cx.error(d);
        true
    }

    /// Reports two types that differ in a tuple with an array rest inside them (a function's
    /// parameter, a field, an array's element), where one has another array.
    fn array_rest_inside_error(&mut self, expected: TyId, found: &hir::Expr) -> bool {
        let inside =
            |cx: &Ctx, t: TyId| cx.ty.array_rest_of(t).is_none() && cx.ty.mentions_array_rest(t);
        if !(inside(self.cx, expected) || inside(self.cx, found.ty))
            || !self.cx.erased_alike_but_errors(found.ty, expected)
            || self.cx.readonly_widens(found.ty, expected, true, 0)
        {
            return false;
        }
        let (e, f) = (self.cx.display(expected), self.cx.display(found.ty));
        self.cx.error(
            Diagnostic::error(
                format!("mismatched types: expected `{e}`, found `{f}`"),
                found.span,
            )
            .with_note("the types differ in a tuple type with an array rest: an array may have fewer elements than it needs, and it doesn't convert to an array that may be changed (TypeScript's TS2322, TS4104)"),
        );
        true
    }
}

/// `1 element`, `2 elements`.
fn elements(n: usize) -> String {
    format!("{n} element{}", if n == 1 { "" } else { "s" })
}

impl Ctx<'_> {
    /// Do the types by position `from` (one past the target's own) convert to `to`'s as
    /// themselves, read-only arrays aside, with one union of them all?
    fn readonly_widens_all(&mut self, from: &[TyId], to: &ArrayRest) -> bool {
        (from.iter().enumerate()).all(|(k, &x)| {
            let at = Self::array_rest_at(to, k);
            x == at || (self.erased_alike(x, at) && self.readonly_widens(x, at, true, 0))
        }) && {
            let mut all = to.0.clone();
            all.push(to.1);
            let a = self.elements_union(from, Span::DUMMY);
            let b = self.elements_union(&all, Span::DUMMY);
            a == b || self.erased_alike(a, b)
        }
    }

    /// Does a value of type `t` hold a tuple with an array rest: `t` itself, a part of it, or
    /// a field of an object type in it?
    pub(crate) fn holds_array_rest(&mut self, t: TyId, depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        if self.ty.array_rest_of(t).is_some() {
            return true;
        }
        let mut parts = match self.ty.kind(t) {
            TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..) => return false,
            k => crate::types::contents(k),
        };
        if let Some(members) = self.union_members(t) {
            parts.extend(members);
        } else if let TyKind::Adt(d, args) = self.ty.kind(t).clone() {
            let fields: Vec<TyId> = (self.adt(d).into_iter())
                .filter(|a| a.kind != hir::AdtKind::Class)
                .flat_map(|a| a.fields.iter().map(|f| f.ty))
                .collect();
            parts.extend(
                fields
                    .into_iter()
                    .map(|f| self.subst(f, &args))
                    .collect::<Vec<_>>(),
            );
        }
        parts
            .into_iter()
            .any(|p| self.holds_array_rest(p, depth + 1))
    }
}
