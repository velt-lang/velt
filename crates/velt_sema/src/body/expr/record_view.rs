//! Reads of a record viewed with named members (`crate::index_signatures`): a named member reads
//! as its declared type (next to `any` or `unknown` values, a required one), written `r.name` or
//! `r["name"]`.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::ctor_objects::call_ident;
use super::method_value::{path_text, strip_parens};
use super::record_call::RecordKey;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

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
            return self.nullable_record_value(h, exp);
        }
        let span = h.span;
        let msg = "TypeError: the record has no value at this key";
        Ok(self.checked_present(h, msg, Some(exp), true, span))
    }

    /// The same where the record's values may be `null` (`Record<string, boolean | null>`), and
    /// `exp` takes them: a `null` it holds is one, and a missing key stops the program.
    fn nullable_record_value(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let Some(v) = self.nullable_read(&h) else {
            return Err(h);
        };
        let (read, span) = (h.clone(), h.span);
        let value = self.with_temp("<read>", h, span, span, |s, t| {
            let test = synth(
                E::Binary {
                    op: ast::BinaryOp::StrictEq,
                    lhs: Box::new(t.clone()),
                    rhs: Box::new(synth(E::Lit(ast::Lit::Undefined), span)),
                },
                span,
            );
            let msg = "TypeError: the record has no value at this key";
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

    /// A branch `h` of a conditional used as an `exp`: an open record's read as its `V` where
    /// `exp` holds a `V` and no `undefined`, any other value as it is.
    pub(super) fn record_branch(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        let Some(v) = self.trusted_value(&h).or_else(|| self.nullable_read(&h)) else {
            return h;
        };
        let undefined = self.cx.dynamic(exp).is_some()
            || (self.cx.ty.nothing_of(exp)).is_some_and(|n| hir::Nothing::Undefined.within(n));
        if undefined || !(v == exp || self.cx.form_assignable(v, exp)) {
            return h;
        }
        self.record_value_as(h, v).unwrap_or_else(|h| h)
    }

    /// The `V` that a conditional of arms `t` and `f` reads: one is an open record's read, the
    /// other one too or a `V`.
    pub(super) fn record_arms(&mut self, t: &hir::Expr, f: &hir::Expr) -> Option<TyId> {
        let [a, b] = [t, f].map(|h| self.trusted_value(h).or_else(|| self.nullable_read(h)));
        let v = a.or(b)?;
        let fits = (a == Some(v) || self.cx.widened(t.ty) == v)
            && (b == Some(v) || self.cx.widened(f.ty) == v);
        fits.then_some(v)
    }

    /// The open record's read `h` of a key a test found there (`proven_read`), as its `V`.
    pub(super) fn record_proven(&mut self, h: hir::Expr) -> hir::Expr {
        match self.trusted_value(&h).or_else(|| self.nullable_read(&h)) {
            Some(v) => self.record_value_as(h, v).unwrap_or_else(|h| h),
            None => h,
        }
    }

    /// The `V` of the open record's read `h` (or a trusted local's) where `V` is a type with
    /// `null`: `h` is a `V | undefined`, an option of `V`.
    pub(super) fn nullable_read(&self, h: &hir::Expr) -> Option<TyId> {
        let v = *self.f.record_reads.get(&h.span)?;
        let fits = self.cx.ty.nothing_of(v) == Some(hir::Nothing::Null)
            && self.cx.ty.nothing_of(h.ty) == Some(hir::Nothing::Both)
            && self.cx.ty.opt_payload(h.ty) == Some(v);
        fits.then_some(v)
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

/// The branch of the conditional `cond ? then : els` that reads the key `cond` finds in the same
/// object: `then` of `k in r ? r[k] : d` or `Object.hasOwn(r, k) ? r[k] : d`, `els` of
/// `!(k in r) ? d : r[k]`. The object and the key are paths, or the key a literal string.
pub(super) fn proven_read<'a>(
    cond: &ast::Expr,
    then: &'a ast::Expr,
    els: &'a ast::Expr,
) -> Option<&'a ast::Expr> {
    let (object, key) = match &strip_parens(cond).kind {
        E::Unary {
            op: ast::UnaryOp::Not,
            expr,
        } => return proven_read(expr, els, then),
        E::Binary {
            op: ast::BinaryOp::In,
            lhs,
            rhs,
        } => (&**rhs, &**lhs),
        E::Call { callee, args, .. } => match (&callee.kind, args.as_slice()) {
            (E::Member { object, prop, .. }, [r, k])
                if prop.name == "hasOwn" && path_text(object).as_deref() == Some("Object") =>
            {
                (r, k)
            }
            _ => return None,
        },
        _ => return None,
    };
    let E::Index {
        object: read,
        index,
        ..
    } = &strip_parens(then).kind
    else {
        return None;
    };
    let same_object = path_text(object).is_some_and(|p| path_text(read) == Some(p));
    let same_key = match (&strip_parens(key).kind, &strip_parens(index).kind) {
        (E::Lit(ast::Lit::Str(a)), E::Lit(ast::Lit::Str(b))) => a == b,
        _ => path_text(key).is_some_and(|k| path_text(index) == Some(k)),
    };
    (same_object && same_key).then_some(then)
}
