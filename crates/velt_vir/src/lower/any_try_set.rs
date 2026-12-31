//! `Glue::AnyTrySet`, slot 19 of the `any` tables in a program that writes through a record view
//! (`Boxing::any_try_writes`): `(data, key: *string, v: *any) -> u8`, the source's own write that
//! record_view.rs tries first. For a class instance or an object type it decides every key:
//! - a field that takes the value as it is gets it, the old value dropped, with `ST_OK`: a value
//!   of the field's own type (`any_holds_own`), any value in an `any` field, a string of a string
//!   literal type's, a number converted to the field's number type as `AnySet` does, a value of a
//!   field of a type `AnySet` has no conversion to (an enum, a union with a literal);
//! - a setter, or a field that takes the value after another conversion (any_fits.rs: a nothing
//!   into an option, a value one member of a union takes, an array of another type), answers
//!   `ST_SLOW`, and std writes it through `AnySet` as without a view;
//! - a value the field's type can't hold and a `readonly` field (`ST_KIND`), a method and
//!   `constructor` (`ST_MEMBER`), a getter alone (`ST_GETTER`), a value a setter can't take
//!   (`ST_SETTER`) and a typed array (`ST_TYPED`): std raises a `TypeError`
//!   (std/lang/hooks/record_refusal.velt `writeRefusal`);
//! - a key the shape has no member for answers `ST_ABSENT`: std stops with Node's `TypeError`
//!   for an object that takes no new keys (#4472); `ST_SLOW` where the type's objects keep keys it
//!   lacks (#5360), which take it;
//! - a field of a frozen object (a freezable type's mark, frozen_mark.rs) answers
//!   `ST_FROZEN_FIELD`: the view's write site throws Node's `TypeError` (record_view.rs).
//!
//! For a record it is the record's own write of a value of its value type; a value that type
//! can't hold answers `ST_MISFIT` (any_record_misfit.rs), any other `ST_UNSUPPORTED`.
//!
//! A record takes a value of its own type under any key the same way. An array answers `ST_KIND`
//! for a value its elements don't take. Another source (a proxy), or another value of an array,
//! answers `ST_UNSUPPORTED`, and std decides. `*v` is the caller's unless the answer is
//! `ST_OK`. So a write the source takes costs one call and the key's comparisons, with no test
//! before it.

use velt_sema::hir::{DynMemberKind, FloatTy, LitValue, TyId, TyKind};

use super::any_fits::Fits;
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::glue::Glue;
use super::FnLower;
use crate::vir::{self, Operand, Place, Proj, Rvalue};

/// The slot of `Glue::AnyTrySet`.
pub(super) const SLOT_TRY_SET: i128 = 19;
/// A value the field's type can't hold, or a `readonly` field: std raises a `TypeError`, as for the
/// four statuses after `ST_FROZEN_FIELD`.
pub(super) const ST_KIND: i128 = 4;
/// A value a setter, or the field after a conversion, takes: std writes it through `AnySet`.
pub(super) const ST_SLOW: i128 = 5;
/// A key the shape has no member for: std stops (module docs).
pub(super) const ST_ABSENT: i128 = 6;
/// A field of a frozen object (`Object.freeze`, #2623): not written; the view's write site throws
/// Node's `TypeError` (record_view.rs).
pub(super) const ST_FROZEN_FIELD: i128 = 7;
/// A value the source, a record of typed values, can't hold (`any_record_misfit.rs`, #5343): not
/// written; the `TypeError`'s message is in its place, and the view's write site stops with it.
pub(super) const ST_MISFIT: i128 = 8;
/// A member that is no field: a method, `constructor`.
pub(super) const ST_MEMBER: i128 = 9;
/// A getter with no setter.
pub(super) const ST_GETTER: i128 = 10;
/// A value a setter's parameter can't hold.
pub(super) const ST_SETTER: i128 = 11;
/// A typed array, whose elements are not written through `any` yet (#924).
pub(super) const ST_TYPED: i128 = 12;

impl FnLower<'_, '_> {
    /// The body of `Glue::AnyTrySet` for `ty` (module docs).
    pub(super) fn any_try_set_body(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        v: vir::Local,
        ty: TyId,
    ) {
        if self.is_proxy(ty) || self.fn_props(ty) {
            return self.ret_status(ST_UNSUPPORTED);
        }
        if let Some((k, val)) = self.prelude_record(ty) {
            // A record takes any key: its `[RECORD_SET]`, of a value of its own type.
            if !self.cx.is_dynamic(val) {
                if !self.holds_as_is(val) {
                    self.record_misfit((key, v), ty, val);
                    return self.ret_status(ST_UNSUPPORTED);
                }
                let any = self.cx.any_ty();
                let vpl = self.any_out(v);
                let ok = self.any_holds_own(&vpl, any, val);
                let (take, other) = (self.new_block(), self.new_block());
                self.branch(ok, take, other);
                self.switch_to(other);
                self.record_misfit((key, v), ty, val);
                self.ret_status(ST_UNSUPPORTED);
                self.switch_to(take);
            }
            return self.any_set_record(data, key, v, ty, (k, val), true);
        }
        if let TyKind::Array(e) = self.cx.kind(ty) {
            return self.element_kind(v, e);
        }
        let Some((d, _)) = self.plain_adt(ty) else {
            return self.ret_status(ST_UNSUPPORTED);
        };
        if !(self.cx.is_class(ty) || self.cx.is_object(ty)) {
            return self.ret_status(ST_UNSUPPORTED);
        }
        self.any_subclass_dispatch(Glue::AnyTrySet, ty, d, &[data, key, v]);
        let members = self.dyn_members_of(d);
        let readonly: Vec<String> = (members.iter())
            .filter(|m| m.kind == DynMemberKind::ReadonlyField)
            .map(|m| m.name.clone())
            .collect();
        let fields = self.member_fields(d);
        let vp = self.any_value_place(data, ty);
        // A frozen object's fields are not written (`ST_FROZEN_FIELD`); its setters still run.
        let frozen = self.frozen_test(&vp, ty);
        for (i, name) in fields.iter().enumerate() {
            if name.starts_with('#') {
                continue;
            }
            let next = self.on_key(key, name);
            let i = i as u32;
            if !readonly.contains(name) {
                self.unless_frozen(&frozen, |s| s.ret_status(ST_FROZEN_FIELD));
            }
            if readonly.contains(name) {
                self.ret_status(ST_KIND);
            } else if self.cx.cell_field(ty, i).is_some() || self.cx.weak_field(ty, i).is_some() {
                self.ret_status(ST_SLOW);
            } else {
                self.try_set_field(&vp, v, (ty, i));
            }
            self.switch_to(next);
        }
        for m in &members {
            if m.kind != DynMemberKind::Setter || fields.contains(&m.name) {
                continue;
            }
            let next = self.on_key(key, &m.name);
            let pt = (self.ready_with(ty, m, true))
                .and_then(|r| {
                    let f = self.cx.fn_def(r.def);
                    let pt = f.params.get(1).map(|p| p.ty);
                    pt.map(|t| self.cx.subst(t, &r.targs))
                })
                .filter(|&pt| self.cx.any_unboxable(pt) || self.fit_only(pt));
            match pt {
                Some(pt) => self.slow_if_fits(v, pt, ST_SETTER),
                None => self.ret_status(ST_SETTER),
            }
            self.switch_to(next);
        }
        // A getter alone, a method, `constructor`.
        let mut other: Vec<(&str, i128)> = (members.iter())
            .filter(|m| m.kind != DynMemberKind::Setter && !fields.contains(&m.name))
            .map(|m| match m.kind {
                DynMemberKind::Getter => (m.name.as_str(), ST_GETTER),
                _ => (m.name.as_str(), ST_MEMBER),
            })
            .collect();
        other.push(("constructor", ST_MEMBER));
        other.sort_unstable();
        other.dedup_by_key(|(name, _)| *name);
        for (name, status) in other {
            let next = self.on_key(key, name);
            self.ret_status(status);
            self.switch_to(next);
        }
        // A standard library class's built-in members (`in` finds them on its prototype).
        if let Some(b) = self.class_builtin(d) {
            if b.typed_len.is_some() {
                return self.ret_status(ST_TYPED);
            }
            self.has_names(key, b.names, ST_MEMBER);
            self.has_names(key, b.extra, ST_MEMBER);
        }
        // A key the shape has no member for: one of those the object keeps, or a new one of them,
        // for a type whose objects keep keys it lacks (extra_keys.rs), which `AnySet` writes.
        if self.cx.extras_slot(ty).is_none() {
            return self.ret_status(ST_ABSENT);
        }
        // Of a frozen object neither: the view's write site throws, as for its fields.
        if frozen.is_some() {
            self.unless_frozen(&frozen, |s| {
                if let Some((_, absent)) = s.extras_find(data, key, ty, None) {
                    s.ret_status(ST_FROZEN_FIELD);
                    s.switch_to(absent);
                }
                s.ret_status(ST_ABSENT);
            });
        }
        self.ret_status(ST_SLOW);
    }

    /// The write of the `any` at `*v` to field `i` of the `ty` at `vp` (module docs).
    fn try_set_field(&mut self, vp: &Place, v: vir::Local, (ty, i): (TyId, u32)) {
        let fty = self.cx.member_ty(ty, i);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let vpl = self.any_out(v);
        let plain = self.cx.written_slot(ty, i).is_none();
        let dynamic = self.cx.is_dynamic(fty);
        let literal = self.str_literals(fty).is_some();
        let number = self.converts_number(fty);
        let own = number || self.holds_as_is(fty);
        // Stored here: a value of the field's own type, any value in an `any` field, a string
        // of a literal type's (which `AnySet` doesn't write).
        if plain && (dynamic || literal || (self.cx.any_unboxable(fty) && own)) {
            let (take, other) = (self.new_block(), self.new_block());
            match (dynamic, literal || number) {
                (true, _) => self.goto(take),
                (false, true) => {
                    self.when_fits(&vpl, fty, Fits::Field, take);
                    self.goto(other);
                }
                (false, false) => {
                    let ok = self.any_holds_own(&vpl, any, fty);
                    self.branch(ok, take, other);
                }
            }
            self.switch_to(take);
            let tmp = Place::local(self.copy_to_temp(Operand::Copy(vpl.clone()), avt));
            let val = match (dynamic, literal) {
                (true, _) => Operand::Copy(tmp),
                (false, true) => self.any_unbox(&tmp, any, fty),
                (false, false) if number => self.any_set_value(v, fty),
                (false, false) => self.any_take_own(&tmp, fty),
            };
            let fp = self.field_place(vp, ty, i);
            // An optional key that becomes present goes last (key_order_word.rs).
            let order = self.order_before_write(&fp, ty, i);
            self.any_replace(fp, val, fty);
            self.order_written(order);
            self.ret_status(ST_OK);
            self.switch_to(other);
            if dynamic || literal {
                return self.ret_status(ST_KIND);
            }
        }
        if self.fit_only(fty) {
            return self.set_fit_field(vp, v, (ty, i));
        }
        if !self.cx.any_unboxable(fty) {
            return self.ret_status(ST_KIND);
        }
        self.slow_if_fits(v, fty, ST_KIND);
    }

    /// The write of the `any` at `*v` to field `i` of the `ty` at `vp`, of a type `AnySet` has no
    /// conversion to (any_fits.rs `fit_only`).
    fn set_fit_field(&mut self, vp: &Place, v: vir::Local, (ty, i): (TyId, u32)) {
        let fty = self.cx.member_ty(ty, i);
        let vpl = self.any_out(v);
        let take = self.new_block();
        self.when_fits(&vpl, fty, Fits::Field, take);
        self.ret_status(ST_KIND);
        self.switch_to(take);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let tmp = Place::local(self.copy_to_temp(Operand::Copy(vpl), avt));
        let val = self.fit_value(&tmp, fty);
        let fp = self.field_place(vp, ty, i);
        let order = self.order_before_write(&fp, ty, i);
        // An optional field that keeps "absent" apart is present once written, as in `AnySet`.
        if let Some(slot) = self.cx.written_slot(ty, i) {
            let mut flag = fp.clone();
            if let Some(Proj::Field(x)) = flag.proj.last_mut() {
                *x = slot;
            }
            self.assign(flag, Rvalue::Use(Self::ctrue()));
        }
        self.any_replace(fp, val, fty);
        self.order_written(order);
        self.ret_status(ST_OK);
    }

    /// Ends the block with `ST_SLOW` where a field or setter parameter of type `t` takes the `any`
    /// at `*v`, else with `other`.
    fn slow_if_fits(&mut self, v: vir::Local, t: TyId, other: i128) {
        let vpl = self.any_out(v);
        let yes = self.new_block();
        self.when_fits(&vpl, t, Fits::Field, yes);
        self.ret_status(other);
        self.switch_to(yes);
        self.ret_status(ST_SLOW);
    }

    /// Of an array of `e`s: `ST_KIND` where an element doesn't take the `any` at `*v`, else
    /// `ST_UNSUPPORTED`, and std writes it. The key may name none of its elements, which std tells.
    fn element_kind(&mut self, v: vir::Local, e: TyId) {
        let vpl = self.any_out(v);
        let fits = self.new_block();
        self.when_fits(&vpl, e, Fits::Field, fits);
        self.ret_status(ST_KIND);
        self.switch_to(fits);
        self.ret_status(ST_UNSUPPORTED);
    }

    /// The strings of `t` when it is a string literal type or a union of them.
    pub(super) fn str_literals(&mut self, t: TyId) -> Option<Vec<String>> {
        if let TyKind::Literal(LitValue::Str(s)) = self.cx.kind(t) {
            return Some(vec![s.to_string()]);
        }
        if !self.cx.is_union(t) {
            return None;
        }
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return None;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let mut out = vec![];
        for k in 0..n {
            match self.cx.variant_tys(t, k)[..] {
                [pt] => match self.cx.kind(pt) {
                    TyKind::Literal(LitValue::Str(s)) => out.push(s.to_string()),
                    _ => return None,
                },
                _ => return None,
            }
        }
        Some(out)
    }

    /// Is `t` a number type other than `number`, whose value an `any` holds as a `number`: an
    /// integer type, `f32` or a storage float?
    fn converts_number(&self, t: TyId) -> bool {
        matches!(
            self.cx.kind(t),
            TyKind::Int(_) | TyKind::Float(FloatTy::F32 | FloatTy::F16 | FloatTy::BF16)
        )
    }

    /// Does a value of type `t` held by an `any` have one test that it is a `t` as it is
    /// (`any_holds_own`), with no conversion (not a union, an option, an enum, a string literal
    /// type, `void`, a dynamic type or a number type but `number`)?
    fn holds_as_is(&mut self, t: TyId) -> bool {
        if self.converts_number(t) {
            return false;
        }
        if self.cx.is_dynamic(t) || self.cx.is_union(t) || self.cx.ty(t) == crate::vir::Ty::Unit {
            return false;
        }
        // An enum's member is held as its number or string.
        if self.any_unboxes_enum(t).is_some() {
            return false;
        }
        !matches!(
            self.cx.kind(t),
            TyKind::Option(..) | TyKind::Literal(velt_sema::hir::LitValue::Str(_))
        )
    }
}
