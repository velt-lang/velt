//! `(x as Record<K, V>)[k]` and `(x as Record<K, V>).name` on an `any` (or `object`) `x`, read
//! or written.
//! TypeScript's assertion converts nothing: the key is read from or written to `x` itself. Velt
//! reads and writes it through `x` as an `any` (`dynamic_write`, `dynamic_member`), so a write
//! reaches the object `x` holds, as in Node, where converting `x` to the record first would
//! check its type (a `Record<string, any>` is not a `Record<string, V>`) and write into a copy.
//! The value written is checked as a `V`; a read is a `V | undefined`, as a record's key is, or
//! a `V` where one is expected.
//! The standard `{} as D` of a deferred `D` (generic_member.rs) is such an `any`: sigx fills
//! `{} as ToSignals<T>` through `(result as Record<string, PropertySignal<unknown>>)[key] = v`.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::hir::{self, Intrinsic, TyId};

impl FnCx<'_, '_> {
    /// `x` of the receiver `x as Record<K, V>` on an `any` `x`, the record type and `V`; `None`
    /// for any other receiver (nothing is checked then).
    pub(super) fn any_as_record<'e>(
        &mut self,
        object: &'e ast::Expr,
    ) -> Option<(&'e ast::Expr, TyId, TyId)> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(object).kind else {
            return None;
        };
        // The assertion's type is resolved again where it is checked as one: only a record is
        // kept here, and its diagnostics are reported there.
        let diags = self.cx.diags.len();
        let target = self.resolve(ty);
        if self.cx.diags.len() > diags {
            self.cx.diags.truncate(diags);
            return None;
        }
        let (_, v) = self.record_args(target)?;
        let t = self.trial_type(expr)?;
        // An `object` too (`(obj as Record<string, T>)[key]` with `obj: object`, #930): it holds
        // an object, read as an `any` reads it.
        matches!(self.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Object))
            .then_some((&**expr, target, v))
    }

    /// The assignment target `(x as Record<K, V>)[k]` / `.name` on an `any` `x`: `x` as the
    /// dynamic receiver, a value written checked as `V`; `None` for another receiver.
    pub(super) fn any_as_record_target(
        &mut self,
        object: &ast::Expr,
    ) -> Option<Option<super::assign::AssignTarget>> {
        let (x, _, v) = self.any_as_record(object)?;
        let obj = self.record_receiver(x);
        match self.dynamic_write_receiver(obj) {
            Ok(d) => Some(d.map(|d| super::assign::AssignTarget::Dynamic(d, Some(v)))),
            Err(_) => None,
        }
    }

    /// `(x as Record<K, V>).name` read on an `any` `x` (`any_as_record_read`).
    pub(super) fn any_as_record_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        optional: bool,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let key = AnyRecordKey::Name(prop);
        self.any_as_record_read(object, key, optional, exp, want, span)
    }

    /// `(x as Record<K, V>)[k]` (`?.[k]`: `optional`) read on an `any` `x` (`any_as_record_read`).
    pub(super) fn any_as_record_index(
        &mut self,
        object: &ast::Expr,
        (index, optional): (&ast::Expr, bool),
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        self.any_as_record_read(
            object,
            AnyRecordKey::Index(index),
            optional,
            exp,
            want,
            span,
        )
    }

    /// `(x as Record<K, V>)[k]` / `.name` read on an `any` `x` (module docs); `None` for another
    /// receiver.
    fn any_as_record_read(
        &mut self,
        object: &ast::Expr,
        key: AnyRecordKey<'_>,
        optional: bool,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut {
            return None;
        }
        let (x, record, v) = self.any_as_record(object)?;
        // A required named member next to the index signature (`{ n: number } & Record<string,
        // unknown>`) reads as its own type.
        let named = match &key {
            AnyRecordKey::Name(prop) => Some(prop.name.clone()),
            AnyRecordKey::Index(index) => self.view_key(record, index).map(|k| k.name),
        };
        let member = named.and_then(|n| self.cx.record_view_member(record, &n));
        // `(x as R)?.n` also gives `undefined` for an `x` that is missing.
        let member = match (member, optional) {
            (Some(m), true) => Some(self.cx.ty.option_of(m, hir::Nothing::Undefined)),
            (m, _) => m,
        };
        let read = match (key, optional) {
            // `(x as Record<K, V>)?.name`: `x?.name` on the `any` (`?.[k]` too).
            (AnyRecordKey::Name(prop), true) if self.trial_type(x) == self.any_ty() => {
                self.member(x, prop, true, None, want, span)
            }
            (AnyRecordKey::Index(index), true) if self.trial_type(x) == self.any_ty() => {
                self.index_expr(x, index, true, None, want, span)
            }
            (_, true) => return None,
            (AnyRecordKey::Index(index), false) => {
                let obj = self.record_receiver(x);
                match self.dynamic_index(obj, index, want, span) {
                    Ok(h) | Err(h) => h,
                }
            }
            (AnyRecordKey::Name(prop), false) => {
                let obj = self.record_receiver(x);
                match self.dynamic_get(obj, &prop.name, want, span) {
                    Ok(h) | Err(h) => h,
                }
            }
        };
        if self.cx.ty.is_bottom(read.ty) || self.cx.dynamic(read.ty).is_none() {
            return Some(read);
        }
        // A `V` where one is expected (`return (o as Record<string, T>)[k]` in a function
        // returning `T`, as TypeScript types the read): a missing key is then a `TypeError` at
        // the read.
        let ty = match self.cx.dynamic(v) {
            _ if member.is_some() => member.unwrap_or(v),
            Some(_) => v,
            None if exp.is_some_and(|e| self.is_but_for_errors(e, v)) => v,
            None => self.cx.ty.option_of(v, hir::Nothing::Undefined),
        };
        // The promise read may reject with anything, which the `Promise<T>` written in the
        // assertion takes (`throws/promise_sites.rs`).
        if let ast::ExprKind::Cast { ty: written, .. } = &strip_parens(object).kind {
            if !self.cx.scopes[self.module].is_std {
                let outer = self.cx.cast_range.replace(written.span);
                self.cx.seed_held_promises(ty, true);
                self.cx.cast_range = outer;
            }
        }
        // A function that throws, or of another type, as the function type written there.
        self.note_read_fn(ty, span);
        let h = self.intrinsic(Intrinsic::AnyTo, vec![read], ty, span);
        self.note_element_cast(&h);
        Some(h)
    }

    /// Is `want` the type `v`, or a promise of the same value: an `await` of one expects one that
    /// rejects with nothing (`n += await (x as Record<string, Promise<number>>)[k]`)?
    fn is_but_for_errors(&self, want: TyId, v: TyId) -> bool {
        let value = self.cx.ty.promise_payload(v);
        want == v || value.is_some() && value == self.cx.ty.promise_payload(want)
    }

    /// `x` of `x as Record<K, V>`, checked, as the `any` whose members are read or written: an
    /// `object` is the same value as an `any`.
    fn record_receiver(&mut self, x: &ast::Expr) -> hir::Expr {
        let obj = self.expr(x, None, Want::Borrow);
        if self.cx.dynamic(obj.ty) != Some(Dynamic::Object) {
            return obj;
        }
        let Some(any) = self.any_ty() else {
            return obj;
        };
        let obj = self.share_if_place(obj);
        match self.coerce_dynamic(obj, any, false) {
            Ok(h) | Err(h) => h,
        }
    }
}

/// The key of [`FnCx::any_as_record_read`].
enum AnyRecordKey<'a> {
    Index(&'a ast::Expr),
    Name(&'a ast::Ident),
}
