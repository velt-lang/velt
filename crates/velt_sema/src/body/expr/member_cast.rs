//! `as` casts: `x as T`, type assertions and brand casts (moved out of `member.rs`, unchanged).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::member::untyped_int;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    pub(crate) fn cast(
        &mut self,
        expr: &ast::Expr,
        ty: &ast::TypeExpr,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.cast_null_value(expr, ty, span) {
            return h;
        }
        let outer = self.cx.objects.never_made.operand_keeps.take();
        let h = self.cast_value(expr, ty, want, span);
        // A cast to the program's interface that may make a value of it (`crate::never_made`):
        // any but a type assertion that keeps its operand's object.
        let keeps = std::mem::replace(&mut self.cx.objects.never_made.operand_keeps, outer);
        if keeps != Some(true) {
            self.cx.note_cast_maker(h.ty);
        }
        self.note_this_cast(ty, &h);
        h
    }

    fn cast_value(
        &mut self,
        expr: &ast::Expr,
        ty: &ast::TypeExpr,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let target = self.resolve(ty);
        let symbol_cast = self.symbol_record_cast(expr, ty, target, span);
        if symbol_cast == Some(super::symbol_record::SymbolCast::Refused) {
            self.expr(expr, None, Want::Borrow);
            return self.error_expr(span);
        }
        if symbol_cast == Some(super::symbol_record::SymbolCast::Checked) {
            // The record a dynamic value holds, checked to be that value itself.
            return self.operand_once(expr, span, |cx, v| {
                let h = cx.type_assertion(v, (target, ty), want, span);
                let source = v.clone();
                cx.record_call(h, velt_common::std_key!(record_symbol_bag), &[source], span)
            });
        }
        if self.dropped_rest_cast(expr, target, span) {
            self.expr(expr, None, Want::Borrow);
            return self.error_expr(span);
        }
        let nothing = self.nothing_cast(expr, target, span);
        if let Some(h) = nothing.or_else(|| self.callable_cast(expr, target, span)) {
            return h;
        }
        if let Some(h) = self.fn_as_generic(expr, (target, ty), want, span) {
            return h;
        }
        if let Some(base) = self.cx.brand_base(target) {
            return self.brand_cast(expr, target, base, want, span);
        }
        let storage = self.cx.ty.is_storage_float(target);
        if !self.cx.ty.is_numeric(target) && !storage && target != self.cx.ty.bool_ {
            if let Some(h) = self.asserted_arms(expr, ty, target, want) {
                return h;
            }
            // Read (and cleared) by `type_assertion` before it checks `expr`.
            let target = self.open_element_errors(expr, ty, target);
            self.open_promise_cast = super::any_promise_cast::rejects_anything(ty);
            // `this.v as string | null` of a value a call may have cleared: that value.
            let as_is = self.cast_narrowed_source(expr) && {
                let raw = self.used_as_is(expr, |s| s.peek_ty(expr));
                let raw = raw.and_then(|t| self.cx.ty.nothing_of(t));
                (self.cx.ty.nothing_of(target))
                    .is_some_and(|n| n == Nothing::Both || raw == Some(n))
            };
            let mark = self.as_is_spans.len();
            if as_is {
                self.mark_value(expr, true);
            }
            let h = self.type_assertion(expr, (target, ty), want, span);
            self.as_is_spans.truncate(mark);
            return h;
        }
        // An integer literal cast to an integer type is an exact integer first, so the cast
        // wraps it: `300 as u8` is `44`, `-1 as u8` is `255`.
        let hint = (untyped_int(expr) && self.cx.ty.is_int(target)).then_some(self.cx.ty.i64);
        let inner = self.expr(expr, hint, Want::Borrow);
        // `u as number` of a union holding a `number` (`string | number`), which TypeScript
        // allows: the member, checked at run time as the other members' assertions are.
        // A `string | number | undefined`'s present value first, as `x!` reads it.
        let core = self.cx.ty.core(inner.ty).unwrap_or(inner.ty);
        let inner = match self.cx.union_members(core) {
            Some(ms) if ms.contains(&target) => {
                let inner = match core == inner.ty {
                    true => inner,
                    false => self.asserted_present(inner, span),
                };
                match self.narrowing_assertion(inner, target, span) {
                    Ok(h) => return h,
                    Err(h) => h,
                }
            }
            _ => inner,
        };
        if self.cx.dynamic(inner.ty).is_some() {
            if storage {
                return self.any_as_storage_cast(inner, target, span);
            }
            let h = self.cast_dynamic(inner, target);
            self.note_view_cast(&h);
            return self.stopped_record_cast(h);
        }
        // `id as string`: a brand's value as its primitive.
        let inner = match self.cx.brand_base(inner.ty) == Some(target) {
            true => return self.unbrand(inner),
            false => inner,
        };
        // `m.get(k) as number` (#1710): the present value, as `m.get(k)!` reads it.
        // Only a number or `bool` payload: another is reported as the value that was cast.
        // A cast the program tests for a nothing keeps the option (`kept_casts`).
        if let Some(h) = self.kept_option_cast(&inner, target, span) {
            return h;
        }
        let scalar =
            |t: &crate::types::Types, p| t.is_numeric(p) || t.is_storage_float(p) || p == t.bool_;
        let inner = match self.cx.ty.core(inner.ty) {
            Some(p) if scalar(&self.cx.ty, p) && !self.cx.ty.has_error(inner.ty) => {
                self.asserted_present(inner, span)
            }
            _ => inner,
        };
        // A literal type casts as its base type (`k as f64` with `k: 1 | 2`).
        let inner = self.widen_value(inner);
        // A value of a type parameter bounded by a primitive as that primitive (`x as number`
        // with `T extends number`, #4025).
        let inner = self.bound_operand(inner);
        // An integer from the standard library made a number (`xs.length as usize`,
        // `s.charCodeAt(i) as i64`) converts from the integer itself: the same value, since
        // such numbers are below 2^53, without a round trip through `f64`. Not to a type that
        // doesn't hold them all (`xs.length as u8`): the number saturates, as it does through a
        // name, where the integer would wrap. One converted to another type before
        // (`(xs.length as u8) as i32`) keeps that conversion.
        let number = inner.ty == self.cx.ty.f64;
        let inner = match inner.kind {
            H::Cast(x)
                if number && self.is_std_api_value(&x) && self.std_int_fits(x.ty, target) =>
            {
                *x
            }
            kind => hir::Expr { kind, ..inner },
        };
        // `l as number` of a numeric enum's value: the number it is.
        let inner = match self.cx.enum_base(inner.ty) == Some(self.cx.ty.f64)
            && !self.cx.ty.is_int(target)
        {
            true => self.enum_number(inner),
            false => inner,
        };
        let src = inner.ty;
        let t = &self.cx.ty;
        let c_like = self.is_c_like_enum(src) && !self.is_string_enum(src);
        // The storage floats (`f16`, `bf16`) convert to and from every number type (#2049).
        let num = |x| t.is_numeric(x) || t.is_storage_float(x);
        let ok = t.is_bottom(src)
            || t.is_bottom(target)
            || (num(src) && num(target))
            || (src == t.bool_ && t.is_int(target))
            || (c_like && t.is_int(target))
            || src == target && (num(src) || src == t.bool_);
        if !ok {
            let (s, d) = (self.cx.display(src), self.cx.display(target));
            self.cx.err(format!("cannot cast `{s}` as `{d}`"), span);
            return self.error_expr(span);
        }
        self.mk(H::Cast(Box::new(inner)), target, span)
    }

    /// `(c ? "only" : r.hydrate) as Strategy` for a union of string literals: each arm asserted
    /// (`c ? ("only" as Strategy) : (r.hydrate as Strategy)`), the same value, so an arm of
    /// another literal union is asserted as one (`literal_union_cast`).
    fn asserted_arms(
        &mut self,
        expr: &ast::Expr,
        ty: &ast::TypeExpr,
        target: TyId,
        want: Want,
    ) -> Option<hir::Expr> {
        let e = super::object_builtins::strip_parens(expr);
        let ast::ExprKind::Cond { cond, then, els } = &e.kind else {
            return None;
        };
        self.string_literals(target)?;
        let arm = |x: &ast::Expr| {
            let kind = ast::ExprKind::Cast {
                expr: Box::new(x.clone()),
                ty: Box::new(ty.clone()),
            };
            Box::new(super::callback::synth(kind, x.span))
        };
        let kind = ast::ExprKind::Cond {
            cond: cond.clone(),
            then: arm(then),
            els: arm(els),
        };
        Some(self.expr(&super::callback::synth(kind, e.span), Some(target), want))
    }

    /// `e as T` for a `T` that is not a number or `bool`: a TypeScript type assertion, which
    /// converts nothing. `e` is typed in the context of `T`, as for an annotation, so a literal
    /// takes the asserted shape (`[["a", 1]] as [string, u8][]`), and must then be a `T`. A
    /// literal type (or a union with one, `"c" as "a" | "c" | null`) takes a value that converts
    /// to it as it is; a wider value (a `string` as `"a" | "b"`) would need a test.
    pub(super) fn type_assertion(
        &mut self,
        expr: &ast::Expr,
        (target, written): (TyId, &ast::TypeExpr),
        want: Want,
        span: Span,
    ) -> hir::Expr {
        // Taken before the operand is checked: a cast within it is its own.
        let open = std::mem::take(&mut self.open_promise_cast);
        if self.reject_flags_cast(expr, target, span) {
            return self.error_expr(span);
        }
        if let Some(h) = self.fn_through_top(expr, (target, written), want, span) {
            return h;
        }
        if let Some(h) = self.empty_as_deferred(expr, target, span) {
            return h;
        }
        // `e as CustomEvent<D>` of an `Event`: checked at run time.
        if let Some(h) = self.class_downcast_cast(expr, target, want, span) {
            return h;
        }
        // `node as A | B` of a base class value: the subclass found at run time.
        if let Some(h) = self.class_union_downcast(expr, target, want, span) {
            return h;
        }
        // `{ hasValue: v.hasValue, … } as ValuePresence<T>`: the member chosen at run time.
        if let Some(h) = self.discriminated_cast(expr, target, span) {
            return h;
        }
        // A narrowed `any` / `unknown` converts as the value it holds, which TypeScript allows
        // where the narrowed type would not cast (`isComponent(t)`, then `t as Function`).
        let path = matches!(
            expr.kind,
            ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. }
        );
        let saved = std::mem::replace(&mut self.dynamic_raw, path.then_some(expr.span));
        // An arrow asserted to a function type returns what it may (`returns::returned`).
        let arrow = super::object_builtins::strip_parens(expr);
        let asserted = matches!(arrow.kind, ast::ExprKind::Arrow { .. })
            && matches!(self.cx.ty.kind(target), TyKind::FnPtr { .. });
        let outer = std::mem::replace(&mut self.asserted_fn, asserted.then_some(arrow.span));
        let hint = self.assertion_hint(arrow, target);
        // `{ id, price } as Product` with `id: string | number`: each value is asserted to its
        // field's type, as TypeScript compares the literal's type with `Product` (TS2352).
        let lit = matches!(arrow.kind, ast::ExprKind::Object(..)).then_some(arrow.span);
        let outer_lit = std::mem::replace(&mut self.asserted_lit, lit);
        // A literal of functions (`[async () => …] as Load[]`): what they throw goes into the
        // function types written there, as for a variable of that type (`throws::fn_flows`).
        let container = matches!(
            arrow.kind,
            ast::ExprKind::Object(..) | ast::ExprKind::Array(..)
        );
        let target_site = container.then(|| self.set_target(Some(written.span)));
        let inner = self.asserted_operand(expr, hint, want);
        self.cx.added_keys.made_of(span, inner.ty);
        if let Some(outer) = target_site {
            self.set_target(outer);
        }
        // `(o as any).k = v` in a `try` with a `catch`: the variable shared, not moved, as one
        // already dynamic is (`shares_in_catch`): a `try` that moves a variable declared outside
        // it keeps its `catch` from the `TypeError` the write may raise (a frozen object's
        // field, a function's read-only property; `catch_any`), and a value converted to `any`
        // is one counted object once the program holds a function there (#5027).
        let inner = match self.shares_in_catch(target) {
            true => self.share_if_place(inner),
            false => inner,
        };
        self.asserted_lit = outer_lit;
        // Whether the cast keeps the object it is given (`crate::never_made`): not a literal,
        // which takes the asserted type.
        let literal = matches!(
            arrow.kind,
            ast::ExprKind::Object(..) | ast::ExprKind::Array(..) | ast::ExprKind::StructLit { .. }
        );
        let keeps = !literal && self.cx.cast_keeps_object(inner.ty, target);
        self.cx.objects.never_made.operand_keeps = Some(keeps);
        // An `object | null` converts as the `object` holding its nothing (#2144).
        let inner = match inner.ty == target {
            true => inner,
            false => self.collapse_object_option(inner),
        };
        (self.dynamic_raw, self.asserted_fn) = (saved, outer);
        // A cast gets past `readonly` (#3061).
        let inner = self.readonly_cast_operand(inner, target);
        // A function value with a rest parameter as a type that passes it nothing (#2787).
        if self.dropped_rest_value(inner.ty, target, span) {
            return self.error_expr(span);
        }
        let inner = self.unknown_promise_operand(inner, target);
        // `v as Promise<T>` of a dynamic `v` may reject with anything (any_promise_cast.rs).
        let open = open && self.cx.dynamic(inner.ty).is_some();
        let target = match open {
            true => self.open_promise_error(target),
            false => self.cast_keeps_rejections(&inner, target),
        };
        // A cast the program tests for a nothing keeps the option (`kept_casts`).
        let kept = self.kept_option_cast(&inner, target, span);
        // A function value stored as the type written: what it throws that type doesn't say goes
        // where it is written, as for a variable of that type (`throws::fn_flows`).
        let site = match self.cx.ty.kind(target) {
            TyKind::FnPtr { .. } => (self.cx.site_in(written.span, target)).or(Some(written.span)),
            _ => None,
        };
        if site.is_some() {
            self.flow_into(&inner, site);
        }
        let outer = self.set_target(site);
        let cast = self.cx.cast_range.replace(written.span);
        // `s as Named` of an interface `Named` extends goes first: a view of it, which it could be
        // in a program with proxies, gives the objects made as an `s` no implementation of
        // `Named`. Not in `assert_value`, which `nothing_assertion` asks about a value without
        // its `undefined`: `(x as Shape | undefined) as Named` is refused.
        let asserted = match kept {
            Some(h) => Ok(h),
            None => (self.adding_object_cast(inner, target, span))
                .or_else(|h| self.written_iface_cast(h, target, span))
                .or_else(|h| self.extending_iface_cast(h, target, span))
                .or_else(|h| self.assert_value(h, target, span)),
        };
        self.cx.cast_range = cast;
        self.set_target(outer);
        let h = match asserted {
            Ok(h) => h,
            Err(h) => (self.present_cast(h, target, span))
                .or_else(|h| self.related_iface_cast(h, target, span))
                .or_else(|h| self.fn_object_cast(h, target, span))
                .or_else(|h| self.bounded_param_cast(h, target, span))
                .unwrap_or_else(|h| self.cast_error(h, target, span)),
        };
        if self.cx.dynamic(target).is_some() {
            self.f.generic_tested.remove(&h.span);
        }
        self.note_view_cast(&h);
        if let Some(read) = self.tested_read(&h, target) {
            self.cx.tested_reads.insert(read);
        }
        if let Some(site) = site {
            self.cx.note_cast_site(h.span, site);
        }
        let h = self.stopped_record_cast(h);
        // The cast's own span, which names the site a `push` argument is stored into
        // (`throws::promise_sites`): its rejections go there.
        match open {
            true => hir::Expr { span, ..h },
            false => h,
        }
    }

    /// The read in `h`, a cast of a variable that a test before it found to hold a `target`, a string, a
    /// number or a `bool` (`if (typeof v === "string") { f(v as string); }`).
    fn tested_read(&mut self, h: &hir::Expr, target: TyId) -> Option<Span> {
        let H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyTo),
            args,
        } = &h.kind
        else {
            return None;
        };
        let of = args.first()?;
        let read = match &of.kind {
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } => args.first()?,
            _ => of,
        };
        let H::Local(l, _) = read.kind else {
            return None;
        };
        let tested = self.surely_holds(l, target) && self.narrowed_to(l) == Some(target);
        tested.then_some(of.span)
    }

    /// `expr` checked as the operand of an assertion, in the context of `hint`. The result of a
    /// call or an `await` asserted to a class (`(await Promise.resolve(a)) as B`) that doesn't
    /// check in it is checked without: its arguments may be of a base class.
    fn asserted_operand(&mut self, expr: &ast::Expr, hint: TyId, want: Want) -> hir::Expr {
        let core = self.cx.ty.core(hint).unwrap_or(hint);
        let class = (self.cx.class_of(core)).and_then(|(d, _)| self.cx.adt(d)?.base);
        let call = matches!(
            super::object_builtins::strip_parens(expr).kind,
            ast::ExprKind::Call { .. } | ast::ExprKind::Await(_)
        );
        if class.is_none() || !call {
            return self.expr(expr, Some(hint), want);
        }
        let mark = crate::body::recheck::Mark::here(self.cx);
        let (frames, errors) = (self.trial_frames(), self.cx.diags.len());
        let h = self.expr(expr, Some(hint), want);
        if self.cx.diags.len() == errors {
            return h;
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        self.expr(expr, None, want)
    }

    /// Checked value `inner` asserted to `target` (`x as T` once `x` is checked), or `Err`
    /// with it when the assertion is not allowed.
    pub(super) fn assert_value(
        &mut self,
        inner: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // An `undefined` value as a `void`: evaluated, and nothing to rule out.
        if target == self.cx.ty.unit && inner.ty == self.cx.ty.undefined() {
            let stmt = hir::Stmt {
                span: inner.span,
                kind: hir::StmtKind::Expr(inner),
            };
            let unit = self.unit_expr(span);
            return Ok(self.with_temps_value(vec![stmt], unit));
        }
        if self.cx.dynamic(inner.ty).is_some() {
            if let Ok(h) = self.dynamic_as_class(inner.clone(), target, span) {
                return Ok(h);
            }
            if let Ok(h) = self.coerce_dynamic(inner.clone(), target, true) {
                return Ok(h);
            }
        }
        // `as` converts to or from a tuple with an array rest as an assignment does (`array_rest.rs`).
        let ty = &self.cx.ty;
        if ty.mentions_array_rest(inner.ty) || ty.mentions_array_rest(target) {
            return (self.try_coerce(inner, target))
                .or_else(|h| self.narrowing_assertion(h, target, span));
        }
        // A symbol as a union whose one symbol member is `typeof K`: checked to be `K`.
        let inner = match self.symbol_as_unique_member(inner, target) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // `x as Suspend` for `x: { p } | symbol`: its symbol checked the same way.
        let inner = match self.union_as_unique_members(inner, target) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        let inner = match self.erased_form_cast(inner, target) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        // `x as object` of an unbounded `T` (issue #926): checked at run time.
        self.object_view_cast(inner, target, span)
            .or_else(|h| self.try_coerce(h, target))
            .or_else(|h| self.set_as_fns(h, target, true))
            .or_else(|h| self.literal_union_cast(h, target, span))
            .or_else(|h| self.value_as_enum(h, target, span))
            .or_else(|h| self.param_as_object(h, target))
            .or_else(|h| self.param_as_object_part(h, target))
            .or_else(|h| self.narrowing_assertion(h, target, span))
            .or_else(|h| self.iface_class_cast(h, target, span))
            .or_else(|h| self.any_base_class_cast(h, target, span))
            .or_else(|h| self.union_view_cast(h, target, span))
            .or_else(|h| self.array_view_cast(h, target, span))
            .or_else(|h| self.generic_assertion(h, target))
            .or_else(|h| self.comparable_cast(h, target, span))
            .or_else(|h| self.generic_fixed_assertion(h, target))
            .or_else(|h| self.base_class_value_cast(h, target, span))
            .or_else(|h| self.nothing_assertion(h, target, span))
    }

    /// `x as UserId`: brands a value of the brand's primitive `base` (or one that converts to
    /// it, such as a literal), keeping the value.
    fn brand_cast(
        &mut self,
        expr: &ast::Expr,
        target: TyId,
        base: TyId,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        let inner = self.expr(expr, Some(base), want);
        let inner = self.unbrand(inner);
        match self.try_coerce(inner, base) {
            // `s as typeof K` (a `unique symbol`): checked, since only `K` has that type.
            Ok(h) if self.unique_symbol_of(target).is_some() => {
                let d = self.unique_symbol_of(target).expect("ICE: unique symbol");
                self.checked_unique(h, d, target)
            }
            Ok(mut h) => {
                h.ty = target;
                h
            }
            Err(h) => {
                let (s, d) = (self.cx.display(h.ty), self.cx.display(target));
                self.cx.error(
                    Diagnostic::error(format!("cannot cast `{s}` as `{d}`"), span).with_note(
                        format!(
                            "`{d}` is a branded `{}`: only a `{}` can be branded",
                            self.cx.display(base),
                            self.cx.display(base)
                        ),
                    ),
                );
                self.error_expr(span)
            }
        }
    }
}
