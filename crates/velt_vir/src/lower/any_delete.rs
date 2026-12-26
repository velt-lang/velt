//! `delete x[key]` of an `any` that is not a proxy (`Intrinsic::AnyDelete`, std only; issue
//! #823, hir_encodings.md "Proxy and Reflect"): one indirect call through slot 15 of the
//! descriptor, `AnyDelete (data, key: *string) -> u8`, present only when the program has such a
//! delete (`Boxing::any_delete`). The slot answers `DEL_FALSE`, `DEL_TRUE`, `DEL_FIXED` or
//! `DEL_UNSUPPORTED` (each of the last two a `TypeError`):
//!
//! - a `Record<string, V>`: its entry is removed (`[RECORD_DELETE]`), `true`; a property
//!   `Object.defineProperty` defined on it is as for an object below (`FnLower::record_defined`);
//! - class instances and object types: an object type's optional field is made absent, `true`;
//!   a frozen object's own property (a freezable type's mark, frozen_mark.rs) is `false`;
//!   a key the value does not have as its own (a class's methods and accessors live on its
//!   prototype) is `true`; a fixed field and a class's field, optional or not (but for one it only
//!   declares), which Velt cannot remove, are not supported (`DEL_FIXED`; a record view's delete says `false`, for Node's
//!   own `TypeError` for an object that keeps its properties, std/lang/hooks/any_record.velt);
//! - arrays: `length` is `false` (not configurable, as in Node); other keys come later;
//! - a property `Object.defineProperty` added to an object (any_added_props.rs): a configurable
//!   one is removed, `true`; one that is not is `false`, and the delete site throws Node's
//!   `TypeError` (strict code, velt_sema `proxy.rs`).

use velt_sema::hir::{DynMemberKind, Nothing, TyId, TyKind};

use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::FnLower;
use super::{cint, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

pub(super) const SLOT_DELETE: i128 = 15;

pub(super) const DEL_FALSE: i128 = 0;
const DEL_TRUE: i128 = 1;
const DEL_UNSUPPORTED: i128 = 2;
/// A property of a fixed shape, which stays.
const DEL_FIXED: i128 = 3;
/// An optional field of a class, which can't be absent.
const DEL_CLASS_FIELD: i128 = 4;

impl FnLower<'_, '_> {
    /// `AnyDelete`: `delete o[k]` with a string key on a value that is not a proxy; `refuses`:
    /// `false` for a property of a fixed shape, in place of the `TypeError`.
    pub(super) fn any_delete(
        &mut self,
        o: &velt_sema::hir::Expr,
        k: &velt_sema::hir::Expr,
        refuses: bool,
    ) -> Operand {
        self.cx.note_any_delete();
        // As a write (`any_set`), a delete must reach the object itself: an object type
        // converted to `any` is then one counted object, never a copy.
        let any = self.cx.any_ty();
        self.cx.note_identity(any);
        let kt = self.sub(k.ty);
        let kv = self.expr(k);
        if self.dead() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let kp = self.place_of(kv, kt);
        let (data, desc) = self.any_receiver(o);
        if self.dead() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let ka = self.addr(kp);
        let st = self.any_slot(desc, SLOT_DELETE, vec![data, ka], vec![Ty::Ptr; 2]);
        let bad = self.rvalue_temp(
            Ty::Bool,
            match refuses {
                true => Rvalue::Binary(BinOp::Eq, st.clone(), cint(DEL_UNSUPPORTED, Ty::U8)),
                false => Rvalue::Binary(BinOp::Ge, st.clone(), cint(DEL_UNSUPPORTED, Ty::U8)),
            },
        );
        let (no, ok) = (self.new_block(), self.new_block());
        self.branch(bad, no, ok);
        self.switch_to(no);
        if !refuses {
            let whys = [
                (
                    DEL_FIXED,
                    "TypeError: Cannot delete a property that the object's own type always has. \
                     Declare it optional there (`x?: T`), or make a new object without it",
                ),
                (
                    DEL_CLASS_FIELD,
                    "TypeError: Cannot delete a field of a class's instance. Set it to \
                     `undefined`, or hold it in an object type",
                ),
            ];
            for (why, text) in whys {
                let (here, other) = (self.new_block(), self.new_block());
                let is = Rvalue::Binary(BinOp::Eq, st.clone(), cint(why, Ty::U8));
                let is = self.rvalue_temp(Ty::Bool, is);
                self.branch(is, here, other);
                self.switch_to(here);
                self.panic_msg(text);
                self.terminate(Terminator::Unreachable);
                self.switch_to(other);
            }
        }
        self.panic_msg(
            "TypeError: deleting a property of this value through `any` is not supported yet (#823)",
        );
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
        self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st, cint(DEL_TRUE, Ty::U8)),
        )
    }

    /// The body of the delete slot (module docs) for `ty`.
    pub(super) fn any_delete_glue(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        self.push_scope(ScopeKind::Block);
        self.any_delete_body(data, key, ty);
        self.scopes.pop();
    }

    fn any_delete_body(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        if self.is_proxy(ty) {
            // The prelude runs a proxy's `deleteProperty` trap itself.
            return self.ret_status(DEL_UNSUPPORTED);
        }
        if self.prelude_record(ty).is_some() {
            return self.any_delete_record(data, key, ty);
        }
        if self.fn_props(ty) {
            // A class's own static member can't go: the class itself reads it.
            self.class_static_in(data, key, ty, DEL_UNSUPPORTED);
            return self.fn_prop_delete(data, key, ty, DEL_TRUE);
        }
        if let Some((d, _)) = self.plain_adt(ty) {
            // A value struct held by an `any` is a copy: a change would not reach the original.
            if !(self.cx.is_class(ty) || self.cx.is_object(ty)) {
                return self.ret_status(DEL_UNSUPPORTED);
            }
            self.any_subclass_dispatch(Glue::AnyDelete, ty, d, &[data, key]);
            let class = self.cx.is_class(ty);
            let fields: Vec<(String, bool)> = self
                .cx
                .adt_def(d)
                .fields
                .iter()
                .map(|f| (f.name.clone(), f.optional || f.cell))
                .collect();
            let vp = self.any_value_place(data, ty);
            // A frozen object's own properties are not configurable (`Object.freeze`, a freezable
            // type's mark, frozen_mark.rs): each refuses, `false`, whatever its shape.
            let frozen = self.frozen_test(&vp, ty);
            for (i, (name, optional)) in fields.iter().enumerate() {
                if name.starts_with('#') {
                    continue;
                }
                let next = self.on_key(key, name);
                self.unless_frozen(&frozen, |s| {
                    if let Some(there) = s.optional_there(&vp, ty, i as u32) {
                        let absent = s.new_block();
                        s.when(there, absent);
                        s.ret_status(DEL_FALSE);
                        s.switch_to(absent);
                        return s.ret_status(DEL_TRUE);
                    }
                    s.ret_status(DEL_FALSE)
                });
                let fty = self.cx.member_ty(ty, i as u32);
                // A class's fields are its own properties even when optional (`undefined`), so
                // removing one would leave a key Velt still lists.
                // But one it only declares, as the class of an object literal with `this` does, is no
                // key once deleted.
                let declared = class && self.cx.adt_def(d).fields[i].declared_only;
                // One that holds anything (`f?: unknown`) is absent by its presence flag.
                let dynamic =
                    self.cx.is_dynamic(fty) && self.cx.presence_slot(ty, i as u32).is_some();
                if *optional
                    && (!class || declared)
                    && (dynamic || matches!(self.cx.kind(fty), TyKind::Option(..)))
                {
                    let fp = self.field_place(&vp, ty, i as u32);
                    if let Some(slot) = self.cx.presence_slot(ty, i as u32) {
                        let mut flag = fp.clone();
                        if let Some(Proj::Field(x)) = flag.proj.last_mut() {
                            *x = slot;
                        }
                        let f = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
                        self.assign(flag, Rvalue::Use(f));
                    }
                    let none = match dynamic {
                        true => {
                            let vt = self.cx.ty(fty);
                            let none = Place::local(self.temp(vt));
                            self.any_nothing_into(Nothing::Undefined, &none);
                            Operand::Copy(none)
                        }
                        false => self.none_value(fty),
                    };
                    self.any_replace(fp.clone(), none, fty);
                    if declared {
                        self.class_order_deleted(&fp, ty, i as u32);
                    }
                    self.extras_forget(&vp, ty, i as u32);
                    self.ret_status(DEL_TRUE);
                } else {
                    self.ret_status(match *optional && class {
                        true => DEL_CLASS_FIELD,
                        false => DEL_FIXED,
                    });
                }
                self.switch_to(next);
            }
            // An object type's methods and accessors are its own properties, which Velt cannot
            // remove; a class's live on its prototype.
            if !self.cx.is_class(ty) {
                for m in self.dyn_members_of(d) {
                    if m.kind == DynMemberKind::ReadonlyField
                        || fields.iter().any(|(n, _)| *n == m.name)
                    {
                        continue;
                    }
                    let next = self.on_key(key, &m.name);
                    self.unless_frozen(&frozen, |s| s.ret_status(DEL_FALSE));
                    self.ret_status(DEL_FIXED);
                    self.switch_to(next);
                }
            }
            // A key the object has that its type lacks (extra_keys.rs).
            self.extras_delete((data, key), ty, DEL_TRUE);
            // A property `defineProperty` added (any_added_props.rs).
            if self.added_props() {
                self.added_delete(data, key, DEL_TRUE);
            }
            return self.ret_status(DEL_TRUE);
        }
        match self.cx.kind(ty) {
            TyKind::Array(_) => {
                let next = self.on_key(key, "length");
                self.ret_status(DEL_FALSE);
                self.switch_to(next);
                self.ret_status(DEL_UNSUPPORTED);
            }
            _ => self.ret_status(DEL_UNSUPPORTED),
        }
    }

    /// `delete r[key]` for a `Record<string, V>`: its `[RECORD_DELETE]`.
    fn any_delete_record(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        let (k, _) = self
            .prelude_record(ty)
            .unwrap_or_else(|| super::ice("record"));
        let del = self.plain_adt(ty).and_then(|(d, _)| {
            self.dyn_members_of(d).into_iter().find(|m| {
                m.name == velt_common::std_key!(record_delete) && m.kind == DynMemberKind::Method
            })
        });
        let ready = del.and_then(|m| self.ready(ty, &m));
        let Some(r) = ready.filter(|_| matches!(self.cx.kind(k), TyKind::Str)) else {
            return self.ret_status(DEL_UNSUPPORTED);
        };
        if let Some((v, plain)) = self.record_defined(data, ty) {
            let this = ty::Record::arg(self.any_this(data, ty));
            let key = ty::Str::arg(Operand::Copy(Place::local(key)));
            let gone = hooks::record_defined_delete(self, [v], this, key)
                .emit(self)
                .op();
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(gone, yes, no);
            self.switch_to(yes);
            self.ret_status(DEL_TRUE);
            self.switch_to(no);
            self.ret_status(DEL_FALSE);
            self.switch_to(plain);
        }
        let kvt = self.cx.ty(k);
        let kp = self.deref_param(key, k);
        let ks = self.share_value(Operand::Copy(kp), k);
        let kslot = Place::local(self.copy_to_temp(ks, kvt));
        let this = self.any_this(data, ty);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = Place::local(self.temp(avt));
        self.any_invoke(&r, this, vec![(kslot, k)], &out);
        self.drop_glue(out, any);
        self.ret_status(DEL_TRUE);
    }
}
