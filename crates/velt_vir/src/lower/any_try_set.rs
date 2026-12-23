//! `Glue::AnyTrySet`, slot 19 of the `any` tables in a program that writes through a record view
//! (`Boxing::any_try_writes`): `(data, key: *string, v: *any) -> u8`, the source's own write that
//! record_view.rs tries first. For a class instance or an object type it decides every key:
//! - a field that takes the value as it is gets it, the old value dropped, with `ST_OK`: a value
//!   of the field's own type (`any_holds_own`), any value in an `any` field, a string of a string
//!   literal type's;
//! - a setter, or a field that takes the value after a conversion (`value_accepts`: a number into
//!   an integer field, a nothing into an option, a value one member of a union takes), answers
//!   `ST_SLOW`, and std writes it through `AnySet` as without a view;
//! - a value the field's type can't hold, a method, a getter alone, `constructor` or a
//!   `readonly` field answers `ST_KIND`: the view becomes the copy that takes it
//!   (std/lang/hooks/any_record.velt, module docs);
//! - a key the shape has no member for answers `ST_ABSENT`: std stops with Node's `TypeError`
//!   for an object that takes no new keys (#4472);
//! - a field of a frozen object (a freezable type's mark, frozen_mark.rs) answers
//!   `ST_FROZEN_FIELD`: the view's write site throws Node's `TypeError` (record_view.rs).
//!
//! A record takes a value of its own type under any key the same way; another source (an array,
//! a proxy) answers `ST_UNSUPPORTED`, and std decides. `*v` is the caller's unless the answer is
//! `ST_OK`. So a write the source takes costs one call and the key's comparisons, with no test
//! before it.

use velt_sema::hir::{DynMemberKind, LitValue, TyId, TyKind};

use super::any::{TAG_NULL, TAG_NUMBER, TAG_STRING, TAG_UNDEFINED};
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::glue::Glue;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// The slot of `Glue::AnyTrySet`.
pub(super) const SLOT_TRY_SET: i128 = 19;
/// A value no member of that key takes (a primitive or object the field's type can't hold, a
/// method): the view becomes the copy that takes it.
pub(super) const ST_KIND: i128 = 4;
/// A value a setter, or the field after a conversion, takes: std writes it through `AnySet`.
pub(super) const ST_SLOW: i128 = 5;
/// A key the shape has no member for: std stops (module docs).
pub(super) const ST_ABSENT: i128 = 6;
/// A field of a frozen object (`Object.freeze`, #2623): not written; the view's write site throws
/// Node's `TypeError` (record_view.rs).
pub(super) const ST_FROZEN_FIELD: i128 = 7;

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
                    return self.ret_status(ST_UNSUPPORTED);
                }
                let any = self.cx.any_ty();
                let vpl = self.any_out(v);
                let ok = self.any_holds_own(&vpl, any, val);
                let (take, other) = (self.new_block(), self.new_block());
                self.branch(ok, take, other);
                self.switch_to(other);
                self.ret_status(ST_UNSUPPORTED);
                self.switch_to(take);
            }
            return self.any_set_record(data, key, v, ty, (k, val), true);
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
                .filter(|&pt| self.cx.any_unboxable(pt));
            match pt {
                Some(pt) => {
                    let vpl = self.any_out(v);
                    let ok = self.value_accepts(&vpl, pt);
                    self.status_if(ok, ST_SLOW, ST_KIND);
                }
                None => self.ret_status(ST_KIND),
            }
            self.switch_to(next);
        }
        // A method, a getter alone, `constructor`: the copy.
        let mut other: Vec<&str> = (members.iter())
            .filter(|m| m.kind != DynMemberKind::Setter && !fields.contains(&m.name))
            .map(|m| m.name.as_str())
            .collect();
        other.push("constructor");
        other.sort_unstable();
        other.dedup();
        for name in other {
            let next = self.on_key(key, name);
            self.ret_status(ST_KIND);
            self.switch_to(next);
        }
        // A standard library class's built-in members (`in` finds them on its prototype), and a
        // typed array's elements: the copy, as before.
        if let Some(b) = self.class_builtin(d) {
            if b.typed_len.is_some() {
                return self.ret_status(ST_KIND);
            }
            self.has_names(key, b.names, ST_KIND);
            self.has_names(key, b.extra, ST_KIND);
        }
        // A key the shape has no member for.
        self.ret_status(ST_ABSENT);
    }

    /// The write of the `any` at `*v` to field `i` of the `ty` at `vp` (module docs).
    fn try_set_field(&mut self, vp: &Place, v: vir::Local, (ty, i): (TyId, u32)) {
        let fty = self.cx.member_ty(ty, i);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let vpl = self.any_out(v);
        let plain = self.cx.presence_slot(ty, i).is_none();
        let dynamic = self.cx.is_dynamic(fty);
        let literal = self.str_literals(fty).is_some();
        // Stored here: a value of the field's own type, any value in an `any` field, a string
        // of a literal type's (which `AnySet` doesn't write).
        if plain && (dynamic || literal || (self.cx.any_unboxable(fty) && self.holds_as_is(fty))) {
            let ok = match dynamic {
                true => Self::ctrue(),
                false => self.value_accepts(&vpl, fty),
            };
            let (take, other) = (self.new_block(), self.new_block());
            self.branch(ok, take, other);
            self.switch_to(take);
            let tmp = Place::local(self.copy_to_temp(Operand::Copy(vpl.clone()), avt));
            let val = match (dynamic, literal) {
                (true, _) => Operand::Copy(tmp),
                (false, true) => self.any_unbox(&tmp, any, fty),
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
        if !self.cx.any_unboxable(fty) {
            return self.ret_status(ST_KIND);
        }
        let ok = self.value_accepts(&vpl, fty);
        self.status_if(ok, ST_SLOW, ST_KIND);
    }

    /// Ends the block with status `yes` where `ok`, else `no`.
    fn status_if(&mut self, ok: Operand, yes: i128, no: i128) {
        let (a, b) = (self.new_block(), self.new_block());
        self.branch(ok, a, b);
        self.switch_to(a);
        self.ret_status(yes);
        self.switch_to(b);
        self.ret_status(no);
    }

    /// Whether a field (or setter parameter) of type `t` takes the `any` at `vp`, as it is or
    /// converted by `AnySet` without a `TypeError`: a value of its own type (`any_holds_own`), a
    /// number for an integer type, a nothing an option has, a value one member of a union takes,
    /// one of a string literal type's strings. A value of another type gives `false`.
    pub(super) fn value_accepts(&mut self, vp: &Place, t: TyId) -> Operand {
        let any = self.cx.any_ty();
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        if self.cx.is_dynamic(t) {
            return Self::ctrue();
        }
        if let Some(lits) = self.str_literals(t) {
            let tag = self.any_tag_of(desc);
            let is_str = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_STRING as i128, Ty::U64));
            let is_str = self.rvalue_temp(Ty::Bool, is_str);
            let (test, no, join) = (self.new_block(), self.new_block(), self.new_block());
            let out = Place::local(self.temp(Ty::Bool));
            self.branch(is_str, test, no);
            self.switch_to(test);
            let data = Operand::Copy(proj(vp, Proj::Field(0)));
            let mut any_eq = Operand::Const(Const::Bool(false), Ty::Bool);
            for l in &lits {
                let lit = self.str_lit(l);
                let la = self.operand_addr(lit, Ty::Agg(STR_AGG));
                let eq = self.str_eq(data.clone(), la);
                any_eq = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, any_eq, eq));
            }
            self.assign(out.clone(), Rvalue::Use(any_eq));
            self.goto(join);
            self.switch_to(no);
            self.assign(
                out.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
            );
            self.goto(join);
            self.switch_to(join);
            return Operand::Copy(out);
        }
        match self.cx.kind(t) {
            TyKind::Int(_) => {
                let tag = self.any_tag_of(desc);
                let n = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_NUMBER as i128, Ty::U64));
                return self.rvalue_temp(Ty::Bool, n);
            }
            TyKind::Option(inner, n) => {
                let tag = self.any_tag_of(desc);
                let own = match (n.has_null(), n.has_undefined()) {
                    (true, true) => Rvalue::Binary(BinOp::Le, tag, cint(TAG_NULL as i128, Ty::U64)),
                    (true, false) => {
                        Rvalue::Binary(BinOp::Eq, tag, cint(TAG_NULL as i128, Ty::U64))
                    }
                    _ => Rvalue::Binary(BinOp::Eq, tag, cint(TAG_UNDEFINED as i128, Ty::U64)),
                };
                let nothing = self.rvalue_temp(Ty::Bool, own);
                let inner = self.value_accepts(vp, inner);
                return self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, nothing, inner));
            }
            _ => {}
        }
        if self.cx.is_union(t) {
            let n = match self.cx.kind(t) {
                TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
                _ => 0,
            };
            let mut out = Operand::Const(Const::Bool(false), Ty::Bool);
            for k in 0..n {
                for pt in self.cx.variant_tys(t, k) {
                    let one = self.value_accepts(vp, pt);
                    out = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, out, one));
                }
            }
            return out;
        }
        if self.any_unboxes_enum(t).is_some() {
            return self.any_holds_member(vp, t);
        }
        if let TyKind::Literal(l) = self.cx.kind(t) {
            return self.any_holds_literal(vp, &l);
        }
        if self.holds_as_is(t) {
            return self.any_holds_own(vp, any, t);
        }
        Operand::Const(Const::Bool(false), Ty::Bool)
    }

    /// The strings of `t` when it is a string literal type or a union of them.
    fn str_literals(&mut self, t: TyId) -> Option<Vec<String>> {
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

    /// Does a value of type `t` held by an `any` have one test that it is a `t` as it is
    /// (`any_holds_own`), with no conversion (not a union, an option, an enum, a string literal
    /// type, `void` or a dynamic type)?
    fn holds_as_is(&mut self, t: TyId) -> bool {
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
