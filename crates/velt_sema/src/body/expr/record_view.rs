//! Reads of a record viewed with named members (`crate::index_signatures`): a named member reads
//! as its declared type (next to `any` or `unknown` values, a required one), written `r.name` or
//! `r["name"]`.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::ctor_objects::call_ident;
use super::object_builtins::strip_parens;
use super::record_call::RecordKey;
use super::setters::synth;
use crate::body::narrow::nothing_word;
use crate::body::{FnCx, Want};
use crate::hir::{self, Nothing, TyId};

impl FnCx<'_, '_> {
    /// `r[k]` of an open record (`record_reads`) where a type that holds no `undefined` is
    /// expected and nothing else converts it. TypeScript types the read as `V` (without
    /// `noUncheckedIndexedAccess`) and trusts that the key is there; Velt checks it, as it checks
    /// `x!`: a missing key stops the program where Node would go on with `undefined`, which a `V`
    /// here cannot hold. Tests and `||` take the read as it is, before any conversion.
    pub(super) fn record_value_as(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let converts = self.cx.ty.nothing_of(h.ty) == Some(hir::Nothing::Undefined)
            && self.cx.ty.opt_payload(h.ty) == Some(exp)
            && self.f.record_reads.contains_key(&h.span);
        if !converts {
            return Err(h);
        }
        let span = h.span;
        let h = match self.key_read_present(h, None, span) {
            Ok(h) => return Ok(h),
            Err(h) => h,
        };
        let msg = super::record_present::NO_VALUE;
        Ok(self.checked_present(h, msg, Some(exp), true, span))
    }

    /// The value `h` as an `exp`, where every other conversion failed: a conditional that reads
    /// an open record (`lazy_reads`), a local declared from one, or the read of a record whose
    /// values may be `null`. Its `undefined` stops the program, a `null` stays.
    pub(super) fn lazy_value_as(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let takes = |s: &mut Self, v: TyId| v == exp || s.cx.form_assignable(v, exp);
        let Some(v) = self.lazy_value(&h).filter(|&v| takes(self, v)) else {
            return Err(h);
        };
        let (read, span) = (h.clone(), h.span);
        let h = match self.trusted_value(&h).is_some() && v == exp {
            true => match self.key_read_present(h, None, span) {
                Ok(h) => return Ok(h),
                Err(h) => h,
            },
            false => h,
        };
        let value = self.with_temp("<read>", h, span, span, |s, t| {
            let test = synth(
                E::Binary {
                    op: ast::BinaryOp::StrictEq,
                    lhs: Box::new(t.clone()),
                    rhs: Box::new(synth(E::Lit(ast::Lit::Undefined), span)),
                },
                span,
            );
            let msg = super::record_present::NO_VALUE;
            let msg = synth(E::Lit(ast::Lit::Str(msg.into())), span);
            let or_null = synth(
                E::Binary {
                    op: ast::BinaryOp::Nullish,
                    lhs: Box::new(t.clone()),
                    rhs: Box::new(synth(E::Lit(ast::Lit::Null), span)),
                },
                span,
            );
            let value = synth(
                E::Cond {
                    cond: Box::new(test),
                    then: Box::new(call_ident("panic", vec![msg], span)),
                    els: Box::new(or_null),
                },
                span,
            );
            s.expr(&value, Some(v), Want::Move)
        });
        match v == exp {
            true => Ok(value),
            false => self.try_coerce(value, exp).map_err(|_| read),
        }
    }

    /// The type without `undefined` that TypeScript gives `h`, a `T | undefined` (above).
    pub(super) fn lazy_value(&self, h: &hir::Expr) -> Option<TyId> {
        let lazy = self.f.lazy_reads.get(&h.span);
        let nullable = |v: &&TyId| self.cx.ty.nothing_of(**v) == Some(Nothing::Null);
        let v = *lazy.or_else(|| self.f.record_reads.get(&h.span).filter(nullable))?;
        let core = |t: TyId| self.cx.ty.core(t).unwrap_or(t);
        self.trusted_value(h).or_else(|| {
            let both = self.cx.ty.nothing_of(h.ty) == Some(Nothing::Both);
            (both && nullable(&&v) && core(h.ty) == core(v)).then_some(v)
        })
    }

    /// Does the conditional of these arms read an open record, and hold an `undefined` for no
    /// other reason?
    pub(super) fn lazy_arms(&self, arms: [(&hir::Expr, &ast::Expr); 2]) -> bool {
        let read = |h| self.trusted_value(h).or(self.lazy_value(h)).is_some();
        let undefined = |(h, e): (&hir::Expr, &ast::Expr)| {
            // A written `null` has the type of the other arm.
            nothing_word(strip_parens(e)) != Some("null")
                && (self.cx.ty.nothing_of(h.ty)).is_some_and(|n| Nothing::Undefined.within(n))
        };
        arms.iter().any(|(h, _)| read(h))
            && arms.iter().all(|&(h, e)| read(h) || !undefined((h, e)))
    }

    /// Notes the conditional at `span` of type `ty`, whose arms are `lazy_arms`.
    pub(super) fn note_lazy_read(&mut self, span: Span, ty: TyId) {
        let core = self.cx.ty.core(ty).unwrap_or(ty);
        let v = match self.cx.ty.nothing_of(ty) {
            Some(Nothing::Undefined) => core,
            Some(Nothing::Both) => self.cx.ty.option_of(core, Nothing::Null),
            _ => return,
        };
        if self.cx.dynamic(core).is_none() {
            self.f.lazy_reads.insert(span, v);
        }
    }

    /// Notes the conditional at `span` as a read by an asserted key when one of its `arms` is.
    pub(super) fn note_lazy_key(&mut self, arms: [&hir::Expr; 2], span: Span) {
        let of = arms
            .iter()
            .find_map(|h| self.f.key_reads.get(&h.span))
            .cloned();
        if let Some(of) = of {
            self.f.key_reads.insert(span, of);
        }
    }

    /// The type of `c ? r[k] : null` where `r` holds no `null`: the read's, with both nothings.
    pub(super) fn lazy_or_null(&mut self, t: &hir::Expr, f: &hir::Expr) -> Option<TyId> {
        let null = |s: &Self, h: &hir::Expr| s.cx.ty.nothing_of(h.ty) == Some(Nothing::Null);
        let read = |s: &Self, h: &hir::Expr| s.trusted_value(h);
        let (v, other) = match (read(self, t), read(self, f)) {
            (Some(v), None) if null(self, f) => (v, f.ty),
            (None, Some(v)) if null(self, t) => (v, t.ty),
            _ => return None,
        };
        let core = self.cx.ty.core(other).unwrap_or(other);
        (core == v || core == self.cx.ty.never).then(|| self.cx.ty.option_of(v, Nothing::Both))
    }

    /// `obj.name` of a record (`obj` checked).
    pub(super) fn record_member_read(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> hir::Expr {
        match self.record_view_read(obj, prop, span) {
            Ok(h) => h,
            Err(obj) => self.record_read(obj, RecordKey::Name(prop), span),
        }
    }

    /// `obj[index]` of a record (`obj` checked): `obj["name"]` reads as `obj.name` does.
    pub(super) fn record_index_read(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        if let Some(prop) = self.view_key(obj.ty, index) {
            if self.cx.record_view_member(obj.ty, &prop.name).is_some() {
                return self.record_member_read(obj, &prop, span);
            }
        }
        self.record_read(obj, RecordKey::Index(index), span)
    }

    /// Is `key` a required named member of the record view `t` (`r.label += "x"` reads it as
    /// its declared type, so a compound assignment is defined)?
    pub(super) fn record_view_key(&mut self, t: hir::TyId, key: &RecordKey<'_>) -> bool {
        self.record_view_key_ty(t, key).is_some()
    }

    /// The declared type of `key` when it is a required named member of the record view `t`.
    pub(super) fn record_view_key_ty(&mut self, t: hir::TyId, key: &RecordKey<'_>) -> Option<TyId> {
        let name = match key {
            RecordKey::Name(id) => id.name.clone(),
            RecordKey::Index(e) => self.view_key(t, e)?.name,
            RecordKey::Computed(_) => return None,
        };
        self.cx.record_view_member(t, &name)
    }

    /// An object literal where `Record<K, V>` (`d`) is expected, as the type `hint`. For a
    /// record view, the value of a required named member is checked against the member's
    /// declared type (`[]` is a `number[]` for `items: number[]`, a callback's parameters get
    /// their types) before it is stored as a `V`.
    pub(super) fn record_view_literal(
        &mut self,
        d: hir::DefId,
        hint: Option<TyId>,
        (k, v): (TyId, TyId),
        props: &[ast::ObjectProp],
        span: Span,
    ) -> hir::Expr {
        let Some(view) = hint.filter(|t| self.cx.record_view(*t).is_some()) else {
            return self.record_literal(d, k, v, props, span);
        };
        // Members whose type the call still infers (`value({ v: "s" })` for an `O<T>`): what the
        // literal gives them.
        let mut given: Vec<(String, TyId)> = vec![];
        let pre = props
            .iter()
            .map(|p| {
                let (name, value) = match p {
                    ast::ObjectProp::KeyValue(n, value) => (n, Some(value)),
                    ast::ObjectProp::Shorthand(n) => (n, None),
                    _ => return None,
                };
                if crate::symbols::is_computed_key(name) {
                    return None;
                }
                let m = self.cx.record_view_member(view, &name.name)?;
                if self.cx.ty.has_error(m) {
                    let h = self.prop_value(name, value, Some(m), true);
                    given.push((name.name.clone(), self.cx.widened(h.ty)));
                    return Some(self.coerce(h, v));
                }
                let h = self.prop_value(name, value, Some(m), true);
                let errors = self.cx.diags.len();
                let h = self.coerce(h, m);
                if self.cx.diags.len() != errors {
                    // Reported against the member's type: not again against the values'.
                    return Some(self.error_expr(h.span));
                }
                Some(self.coerce(h, v))
            })
            .collect();
        self.record_view_missing(view, props, span);
        let mut h = self.record_literal_with(d, k, v, props, pre, span);
        if !given.is_empty() {
            h.ty = self.view_given(view, &given, span).unwrap_or(h.ty);
        }
        h
    }

    /// Record view `view` with the types a literal `given` its members, from which a call infers
    /// the type parameters of the ones not known yet.
    fn view_given(&mut self, view: TyId, given: &[(String, TyId)], span: Span) -> Option<TyId> {
        let (base, tag) = self.cx.record_view(view)?;
        let hir::TyKind::Adt(d, args) = self.cx.ty.kind(tag).clone() else {
            return None;
        };
        let mut fields: Vec<crate::anon::ShapeField> =
            (self.cx.adt(d)?.fields.iter().map(crate::anon::shape_field)).collect();
        for f in &mut fields {
            let known = given.iter().find(|(n, _)| *n == f.name);
            f.ty = match known {
                Some((_, t)) => *t,
                None => self.cx.subst(f.ty, &args),
            };
        }
        let tag = self.cx.anon_type_with(&fields, self.module);
        Some(self.cx.record_view_type(base, tag, self.module, span))
    }

    /// Reports each required named member of record view `view` that literal `props` leaves
    /// out, as TypeScript does (TS2741). A literal with a spread may get it from there.
    fn record_view_missing(&mut self, view: TyId, props: &[ast::ObjectProp], span: Span) {
        if props.iter().any(|p| {
            !matches!(
                p,
                ast::ObjectProp::KeyValue(..) | ast::ObjectProp::Shorthand(_)
            )
        }) {
            return;
        }
        let Some((_, tag)) = self.cx.record_view(view) else {
            return;
        };
        let hir::TyKind::Adt(d, _) = self.cx.ty.kind(tag) else {
            return;
        };
        let required: Vec<String> = match self.cx.adt(*d) {
            Some(a) => a
                .fields
                .iter()
                .filter(|f| !f.optional)
                .map(|f| f.name.clone())
                .collect(),
            None => return,
        };
        let given = |n: &str| {
            props.iter().any(|p| match p {
                ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => k.name == n,
                _ => false,
            })
        };
        let shown = self.cx.display(view);
        for name in required.iter().filter(|n| !given(n)) {
            self.cx.err(
                format!(
                    "missing field `{}` in `{shown}` literal",
                    self.cx.shown_name(name)
                ),
                span,
            );
        }
    }

    /// `obj.name` of a required named member of a record view: its declared type, checked at
    /// run time (an index write may have stored another type, as TypeScript allows); `Err`
    /// gives `obj` back for any other read.
    fn record_view_read(
        &mut self,
        obj: hir::Expr,
        prop: &ast::Ident,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(member) = self.cx.record_view_member(obj.ty, &prop.name) else {
            return Err(obj);
        };
        let obj = self.unview(obj);
        let read = self.record_read(obj, RecordKey::Name(prop), span);
        if self.cx.ty.has_error(read.ty) || read.ty == member {
            return Ok(read);
        }
        let payload = self.cx.ty.opt_payload(read.ty).unwrap_or(read.ty);
        if self.cx.dynamic(payload).is_some() {
            let read = self.collapse_dynamic_option(read);
            // A function: checked at the read, as an object type's member is, so that one that
            // isn't there throws here (`cast_dynamic` would check at the call only).
            let function = matches!(self.cx.ty.kind(member), hir::TyKind::FnPtr { .. });
            if function && !self.cx.has_type_params(member) {
                self.note_cast_fault();
                self.cx.note_fn_view(member, self.module, span);
                return Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![read], member, span));
            }
            return Ok(self.cast_dynamic(read, member));
        }
        // `V | undefined` to the member's narrower type, checked as `read as T` is.
        Ok(self
            .narrowing_assertion(read, member, span)
            .unwrap_or_else(|h| self.cast_dynamic(h, member)))
    }

    /// `recv.name(args)` of a named member that holds a function (`{ f: (x: number) => number } &
    /// Record<string, unknown>`): a call of the member as `recv.name` reads it. `Err(recv)` for
    /// any other call.
    pub(super) fn record_view_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let member = self.cx.record_view_member(recv.ty, &prop.name);
        if !member.is_some_and(|m| self.callable_value(m)) {
            return Err(recv);
        }
        let f = self.record_member_read(recv, prop, span);
        Ok(self.call_value(f, args, span))
    }

    /// A record of another value type where a record view is expected (`Record<string, unknown>`
    /// as `JSXProps`, a view of `Record<string, any>`; TypeScript assigns one to the other): the
    /// value as the view's record, as it converts (`unknown` values as `any` ones), then as the
    /// view. `Err(h)` otherwise.
    pub(super) fn record_to_view(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some((base, _)) = self.cx.record_view(exp) else {
            return Err(h);
        };
        if base == h.ty || self.record_args(h.ty).is_none() {
            return Err(h);
        }
        let mut r = self.try_coerce(h, base)?;
        r.ty = exp;
        Ok(r)
    }
}

impl FnCx<'_, '_> {
    /// The key of `r["name"]` (or `r[k]` with a variable `k` of a string literal type), as the
    /// identifier `r.name` would have, when `t` is a record view.
    pub(super) fn view_key(&mut self, t: TyId, index: &ast::Expr) -> Option<ast::Ident> {
        self.cx.record_view(t)?;
        if let Some(id) = literal_key(index) {
            return Some(id);
        }
        if !matches!(index.kind, ast::ExprKind::Ident(_)) {
            return None;
        }
        match self.trial_type(index).map(|t| self.cx.ty.kind(t).clone()) {
            Some(hir::TyKind::Literal(hir::LitValue::Str(s))) => Some(ast::Ident {
                name: s.to_string(),
                span: index.span,
            }),
            _ => None,
        }
    }
}

/// The key of `r["name"]`, as the identifier `r.name` would have.
fn literal_key(index: &ast::Expr) -> Option<ast::Ident> {
    match &index.kind {
        ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(ast::Ident {
            name: s.clone(),
            span: index.span,
        }),
        ast::ExprKind::Paren(e) => literal_key(e),
        _ => None,
    }
}
