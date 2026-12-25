//! A record, or an object of an object literal type, where a record with `any` or `unknown`
//! values is expected (#379): TypeScript assigns it, and Node keeps the one object. Velt converts
//! it through `any` (`AnyTo(Record<string, any>, x as any)`), which lowering makes a view of the
//! one object (velt_vir lower/record_view.rs): reads and writes through either name reach the
//! same entries, and two conversions of one object are `===`. A write the source can't hold (a
//! key an object type has no field for, a value of another type into a record of other values)
//! stops with a `TypeError` where Node goes on.
//!
//! A fresh record (a literal or a call result nothing else holds) is rebuilt with converted values
//! as before (`widen_fresh`), as nothing can tell; a record of `any` or `unknown` values already
//! is the same value under the other type (`Ctx::same_but_any_unknown`). An interface or a class
//! has no implicit index signature (TS2345), and stays an error.
//!
//! An object of an object literal type (`{ accept: "*/*" } as const`) is a view the same way where
//! a record with string keys of any other value type is expected, when each of its properties is
//! such a value as it stands (`fits_record_value`): a view of typed values reads and writes the
//! object's own (velt_vir lower/record_view.rs "Typed values"). A property that would have to
//! be converted (an object of a wider type) would be another object, and stays an error.

use velt_syntax::ast;

use super::record::RecordKey;
use super::setters::synth;
use crate::body::FnCx;
use crate::hir::{self, AdtKind, TyId, TyKind, UseMode};

/// How deep an object type is followed into records of records (it may be recursive).
const MAX_DEPTH: u32 = 8;

impl FnCx<'_, '_> {
    /// `h` as the record `exp` with `any` or `unknown` values (or that one or `null`), a view of
    /// its object (module docs). `Err(h)` otherwise.
    pub(super) fn record_view_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let core = self.cx.ty.core(exp).unwrap_or(exp);
        let Some((k, v)) = self.record_args(core) else {
            return Err(h);
        };
        if k != self.cx.ty.str_ || self.cx.ty.has_error(h.ty) {
            return Err(h);
        }
        if self.cx.dynamic(v).is_none() {
            let fits = !matches!(h.kind, hir::ExprKind::AdtLit { .. })
                && !self.cx.ty.has_error(v)
                && !self.cx.has_type_params(v)
                && self.fits_record(h.ty, v, 0);
            if !fits {
                return Err(h);
            }
            // Whoever holds the record may list its keys: a copy that left some out would show.
            let seen = crate::object_copies::Seen::Keys;
            self.cx.object_copies.observe(h.ty, h.span, seen);
            return self.through_any(h, exp);
        }
        let source = match self.record_args(h.ty) {
            // A record with `string` or `number` keys (the same keys); a closed one (literal or
            // enum keys) has every key, which a `delete` through the view would break.
            Some((key, from)) => {
                (key == self.cx.ty.str_ || key == self.cx.ty.f64)
                    && self.cx.dynamic(from).is_none()
                    && !super::widen_fresh::is_fresh(&h)
            }
            None => {
                self.implicit_index_signature(h.ty)
                    && !matches!(h.kind, hir::ExprKind::AdtLit { .. })
            }
        };
        if !source {
            return Err(h);
        }
        // `unknown` values are `any` ones before lowering (readonly.rs), so the view type is
        // one: `Record<string, any>`.
        self.cx.any_unknown_views = true;
        self.through_any(h, exp)
    }

    /// Does `...e` in a literal of the record type `ty` spread an object whose properties fit as
    /// they stand (`fits_record`) and are all there, under names?
    pub(super) fn spreads_fitting_object(&mut self, e: &ast::Expr, ty: TyId) -> bool {
        let Some((k, v)) = self.record_args(ty) else {
            return false;
        };
        if k != self.cx.ty.str_ || self.cx.dynamic(v).is_some() || self.cx.has_type_params(v) {
            return false;
        }
        let Some(t) = self.trial_type(e) else {
            return false;
        };
        let named = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => self.cx.adt(*d).is_some_and(|a| {
                (a.fields.iter()).all(|f| !f.optional && !f.name.starts_with('['))
            }),
            _ => false,
        };
        named && self.fits_record(t, v, 0)
    }

    /// `...e` of such an object into the literal in temporary `t` (of type `ty`): its properties
    /// set one by one, in their order, without a view of the object.
    pub(super) fn spread_fitting_object(
        &mut self,
        (t, ty): (hir::LocalId, TyId),
        e: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) {
        let span = e.span;
        for (name, value, _) in self.spread_source(e, stmts) {
            let recv = self.mk(hir::ExprKind::Local(t, UseMode::Borrow), ty, span);
            let key = synth(ast::ExprKind::Lit(ast::Lit::Str(name)), span);
            let writes_at = self.cx.object_copies.record_writes.len();
            let value = self.share_if_place(value);
            let set = self.record_set_checked(recv, RecordKey::Computed(&key), value, span);
            self.unnote_literal_write(writes_at, ty);
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Expr(set),
                span,
            });
        }
    }

    /// Is `t` an object literal type whose every property is a `v` as it stands? One that may be
    /// left out counts by the value it has when it is there, as in TypeScript.
    fn fits_record(&mut self, t: TyId, v: TyId, depth: u32) -> bool {
        let TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
            return false;
        };
        if depth > MAX_DEPTH || !self.implicit_index_signature(t) {
            return false;
        }
        let fields: Vec<(TyId, bool)> = match self.cx.adt(d) {
            Some(a) => a.fields.iter().map(|f| (f.ty, f.optional)).collect(),
            None => return false,
        };
        // A view of `{}` could hold no key.
        !fields.is_empty()
            && fields.into_iter().all(|(ty, optional)| {
                let ty = self.cx.subst(ty, &args);
                let ty = match optional {
                    true => self.cx.ty.opt_payload(ty).unwrap_or(ty),
                    false => ty,
                };
                self.fits_record_value(ty, v, depth)
            })
    }

    /// Is a value of type `t` a `v` without becoming another object: the type itself (a literal's
    /// being its primitive), a member of the union, one that may be missing, or an object that is
    /// a view in its turn?
    fn fits_record_value(&mut self, t: TyId, v: TyId, depth: u32) -> bool {
        let t = self.cx.widened(t);
        let within = self.cx.ty.core(v).unwrap_or(v);
        if t == v || t == within {
            return true;
        }
        if let Some(members) = self.cx.union_members(within) {
            return members.contains(&t);
        }
        match self.record_args(within) {
            Some((k, inner)) if k == self.cx.ty.str_ => self.fits_record(t, inner, depth + 1),
            _ => false,
        }
    }

    /// Does a value of `t` have TypeScript's implicit index signature: an object literal type,
    /// not an interface (a field-only interface is laid out as one) or a class?
    pub(super) fn implicit_index_signature(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _)
            if self.cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Anon)
                && !self.cx.field_only_of.contains_key(d)
                && self.cx.record_view(t).is_none())
    }

    /// Is the record type `t` (or `t | null`) one with `any` or `unknown` values: a conversion to
    /// it is a view, no copy (`comparable_cast`)?
    pub(super) fn record_of_dynamic(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.record_args(core)
            .is_some_and(|(_, v)| self.cx.dynamic(v).is_some())
    }

    /// Is the record type `t` (or `t | null`) one with `string` keys: an `any` converted to it in
    /// the program's own code may be a view of the object it holds, whatever its values
    /// (velt_vir lower/any_to_record.rs, #4809), and a write through it may reach that object.
    pub(super) fn record_of_strings(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.record_args(core)
            .is_some_and(|(k, _)| k == self.cx.ty.str_)
    }

    /// Is the record type `t` (or `t | null`) one with `string` keys and `unknown` values: an
    /// `any` converted to it is a view (`coerce_dynamic`) once `unknown` is `any` for lowering.
    pub(super) fn record_of_unknown(&self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.record_args(core).is_some_and(|(k, v)| {
            k == self.cx.ty.str_ && self.cx.dynamic(v) == Some(crate::any::Dynamic::Unknown)
        })
    }
}
