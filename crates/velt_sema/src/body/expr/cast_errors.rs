//! The error of a type assertion that does not hold (`x as T`, `body/expr/member.rs`).

use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `h as T` of a `T | undefined` (or `| null`) `h` into a `T` that holds no nothing: the
    /// value read as `h!` reads it, then asserted to `T` (#1710: `m.get(k) as number`, which
    /// TypeScript accepts). A nullish value stops the program, as a failed `h!` does. `Err(h)`
    /// when `h` is no such option.
    pub(super) fn present_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let fits = self.cx.ty.opt_payload(h.ty).is_some()
            && self.cx.ty.nothing_of(target).is_none()
            && self.cx.dynamic(h.ty).is_none()
            && self.cx.dynamic(target).is_none()
            && !self.cx.ty.has_error(h.ty);
        if !fits {
            return Err(h);
        }
        // A payload that doesn't assert either is reported as the value that was cast.
        let (orig, mark) = (h.clone(), self.cx.diags.len());
        let present = self.asserted_present(h, span);
        self.assert_value(present, target, span).map_err(|_| {
            self.cx.diags.truncate(mark);
            orig
        })
    }

    /// The payload of the option `h` cast to a type without its nothing, read as `h!` reads it
    /// (`present_cast`; a number or `bool` target too, `member_cast.rs`).
    pub(super) fn asserted_present(&mut self, h: hir::Expr, span: Span) -> hir::Expr {
        let msg = "type assertion failed: the value is null or undefined";
        self.checked_present(h, msg, None, false, span)
    }

    /// `f as { k?: T }` of a function value `f`: a function is an object in JavaScript, whose
    /// properties a program may add (any_fn_props.rs in velt_vir), so the cast reads them as a
    /// conversion through `any` does (`(f as any) as { k?: T }`; sigx's
    /// `(dispose as { __sigxDisposed?: boolean })`). Only to an object type whose members are all
    /// optional: one with a required member TypeScript refuses too (TS2352). `Err(h)` otherwise.
    pub(super) fn fn_object_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let from_fn = matches!(
            self.cx.ty.kind(h.ty),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        );
        let TyKind::Adt(d, _) = *self.cx.ty.kind(target) else {
            return Err(h);
        };
        let optional_object = self.cx.adt(d).is_some_and(|a| {
            a.kind == hir::AdtKind::Anon
                && !a.fields.is_empty()
                && a.fields
                    .iter()
                    .all(|f| f.optional && !f.name.starts_with('#'))
        });
        if !from_fn || !optional_object {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let a = self.compared_operand(h, any);
        let text = self.str_lit("type assertion failed", span);
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![a, text], target, span))
    }

    /// `v as T` where `T extends string | number` and `v` is a value of that union (or of one
    /// `T`'s bound holds): checked at run time as `v as unknown as T` is, against what `T` is at
    /// an instantiation. So is a function value where `T` is bounded by a function type, or by nothing
    /// (`((...a: any[]) => f(...a)) as T`, how a wrapper gives back the type of the function it
    /// wraps, #6528). `Err(h)` where TypeScript sees no overlap.
    pub(super) fn bounded_param_cast(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let TyKind::Param(n) = *self.cx.ty.kind(target) else {
            return Err(h);
        };
        let bound = self.cx.constraint_of(n);
        let function = |cx: &crate::ctx::Ctx, t: TyId| {
            matches!(cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Closure(_))
        };
        let functions = function(self.cx, h.ty) && bound.is_none_or(|b| function(self.cx, b));
        let from = match functions {
            true => self.function_type(h.ty),
            false => h.ty,
        };
        let overlaps = (functions || bound.is_some() && self.cx.union_def(h.ty).is_some())
            && bound.is_none_or(|b| {
                self.cx.form_assignable(b, from) || self.cx.form_assignable(from, b)
            });
        let Some(any) = self.any_ty().filter(|_| overlaps) else {
            return Err(h);
        };
        let a = self.coerce(h.clone(), any);
        self.assert_value(a, target, span).map_err(|_| h)
    }

    /// The function type of a function value of type `t`, a closure's own spelled out.
    fn function_type(&mut self, t: TyId) -> TyId {
        let TyKind::Closure(d) = *self.cx.ty.kind(t) else {
            return t;
        };
        let f = self.cx.fn_info(d);
        let (params, ret, rest) = (f.params.iter().map(|p| p.ty).collect(), f.ret, f.rest);
        self.fn_type_rest(params, ret, None, rest)
    }

    /// The error of `h as target` that does not assert (`Self::assert_value`).
    pub(super) fn cast_error(&mut self, h: hir::Expr, target: TyId, span: Span) -> hir::Expr {
        let h = match self.cast_to_apart_member(h, target) {
            Ok(c) => return c,
            Err(h) => h,
        };
        let nothings = (self.cx.ty.nothing_of(h.ty), self.cx.ty.nothing_of(target));
        if let (Some(from), Some(to)) = nothings {
            if !from.within(to) && !self.cx.ty.has_error(h.ty) {
                // TypeScript keeps the value (`undefined` stays `undefined`); the type
                // `T | null | undefined` that could hold it comes with phase 1b.
                let (s, d) = (self.cx.display(h.ty), self.cx.display(target));
                self.cx.error(
                    Diagnostic::error(
                        format!("a cast from `{s}` to `{d}` is not supported yet (#930)"),
                        span,
                    )
                    .with_note(format!(
                        "the value would stay `{}`, which `{d}` cannot hold yet; convert it instead (`x ?? {}`)",
                        from.word(),
                        to.word()
                    )),
                );
                return self.error_expr(span);
            }
        }
        if !self.cx.ty.has_error(h.ty) && !self.partial_conversion_error(target, h.ty, span) {
            let (s, d) = (self.cx.display(h.ty), self.cx.display(target));
            let diag = Diagnostic::error(format!("cannot cast `{s}` as `{d}`"), span);
            let mut diag = self.cx.with_layout_note(diag, target);
            if let Some(note) = self.cast_refusal_note(h.ty, target) {
                diag = diag.with_note(note);
            }
            if self.cx.has_literal_member(target) {
                diag = diag.with_note(
                    "a value takes a literal type after a test that narrows it (`if (k === \"a\")`)",
                );
            }
            self.cx.error(diag);
        }
        self.error_expr(span)
    }

    /// Why a cast from `from` to `to` is refused, for the shapes TypeScript accepts (one type
    /// assignable to the other) that Velt can't make sound: Velt keeps a value's layout, so a
    /// cast that would change it is no assertion. `None` for other pairs.
    pub(super) fn cast_refusal_note(&mut self, from: TyId, to: TyId) -> Option<String> {
        let (s, d) = (self.cx.display(from), self.cx.display(to));
        // An interface extending the source's: a source that may be `undefined`, a target at
        // other type arguments, or members the object has no room for.
        if self.related_ifaces(from, to) && self.cx.ty.opt_payload(to).is_none() {
            if let Some(core) = self.cx.ty.opt_payload(from) {
                let c = self.cx.display(core);
                return Some(format!(
                    "a `{s}` may be `undefined`, which is no `{d}`; test it first (`if (x)`) and cast the `{c}`"
                ));
            }
            if self.adds_required(from, to) {
                let head = d.split('<').next().unwrap_or(&d).to_string();
                return Some(format!(
                    "a `{d}` is not a `{s}` (their type arguments differ), so the cast can't be checked; cast to `{head}` with the type arguments of `{s}`"
                ));
            }
        }
        // An interface extending the source's, with members the object has no room for.
        if self.related_ifaces(from, to) {
            let have = self.object_members(from).unwrap_or_default();
            let want = self.object_members(to).unwrap_or_default();
            let extra: Vec<String> = (want.iter())
                .filter(|m| !have.iter().any(|h| h.0 == m.0))
                .map(|m| format!("`{}`", m.0))
                .collect();
            if !extra.is_empty() {
                let base = s.split('<').next().unwrap_or(&s).to_string();
                return Some(format!(
                    "`{d}` adds {} to `{s}`: an object keeps the layout it was made with, so one made as a `{s}` has no room for {}; declare {} on `{base}` (optional members are fine) or make the object with {}",
                    extra.join(", "),
                    pronoun(extra.len()),
                    pronoun(extra.len()),
                    pronoun(extra.len()),
                ));
            }
        }
        // The kind of type a cast between instances can't change: a generic type's head, a
        // promise, or a function of so many parameters.
        #[derive(PartialEq)]
        enum Head {
            Generic(hir::DefId),
            Promise,
            Function(usize),
        }
        let head = |k: &TyKind| match k {
            TyKind::Adt(d, a) | TyKind::Dyn(d, a) if !a.is_empty() => Some(Head::Generic(*d)),
            TyKind::Promise(..) => Some(Head::Promise),
            TyKind::FnPtr { params, .. } => Some(Head::Function(params.len())),
            _ => None,
        };
        let (a, b) = (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone());
        match (head(&a), head(&b)) {
            (Some(Head::Function(n)), Some(Head::Function(m))) if n == m => Some(format!(
                "a function value keeps the types it was made with, and a `{s}` can't be called as a `{d}` without converting each argument and its result; wrap it in an arrow that converts them (`(a, b) => f(a as …, b) as …`)"
            )),
            (Some(Head::Promise), Some(Head::Promise)) => Some(format!(
                "a promise keeps the type of the value it settles with, so a `{s}` can't be read as a `{d}`; convert the value where it is awaited (`(await p) as …`)"
            )),
            (Some(x), Some(y)) if x == y => Some(format!(
                "`{s}` and `{d}` are the same type with other type arguments, whose values have other layouts, so the cast would reinterpret the value; convert its members instead, or give both the same type arguments"
            )),
            _ => None,
        }
    }
}

/// "it" or "them", for `n` members.
fn pronoun(n: usize) -> &'static str {
    match n {
        1 => "it",
        _ => "them",
    }
}
