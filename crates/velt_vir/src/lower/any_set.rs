//! Member writes on `any` (phase 1b of #924; hir_encodings.md "any and unknown"):
//! `Intrinsic::AnySet` / `AnySetIndex`, one indirect call through a descriptor slot of the
//! value held, like the reads of any_member.rs. The tables have these slots only when the
//! program has such a write (`Boxing::any_writes`):
//!
//! | slot | entry |
//! |---|---|
//! | 9 | `AnySet`: `(data, key: *string, v: *any) -> u8` |
//! | 10 | `AnySetIndex`: `(data, i: f64, v: *any) -> u8` |
//!
//! The slot owns `*v`: it converts it to the member's type with the checked conversion of
//! `AnyTo` (a `TypeError` for a value of another type, and for a number an integer type can't
//! hold, any_number.rs) and stores it, dropping the old value,
//! or passes it to the member's setter; otherwise it drops it. Besides `ST_OK` and
//! `ST_UNSUPPORTED` the status is `ST_MISSING`: the fixed shape has no such member (Node would
//! add it), or `ST_THREW`: in a program whose calls through `any` throw, a setter threw, and
//! its error is boxed into `*v` (any_threw.rs), which the write site routes as a call's, or
//! `ST_FROZEN`: the field is one of a frozen object's (a freezable type's mark, frozen_mark.rs),
//! left as it was, and the write site throws Node's `TypeError` (`frozen_key_fault`, a runtime
//! fault a `catch` of that function takes) or, in `Reflect.set`, answers `false` (`anyTrySet`), and so
//! for `ST_FROZEN_ADD`, a key the frozen object lacks, and so for `ST_FN_READ_ONLY`, `ST_FN_GETTER_ONLY` and
//! `ST_FN_REDEFINE`: a function's property `Object.defineProperty` made refused the write. A key with only a
//! getter is `ST_REFUSED`: `*v` is the message of Node's `TypeError`; in a program that declares none (std's own classes have some), the slot
//! stops with it.
//!
//! What each concrete type takes: fields of class instances and object types (not `readonly`
//! ones, nor optional fields that keep a present `null` apart), setters, keys of a
//! `Record<string, V>` (added when missing, as in Node), and elements of an array inside its
//! length or just past it (the array grows by one), and an array's `length` made shorter.

use velt_sema::hir::{DynMember, DynMemberKind, TyId, TyKind};

use super::any_fits::Fits;
use super::any_glue::OBJECT_PROTO;
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::any_proxy::ProxyKey;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

pub(super) const SLOT_SET: i128 = 9;
pub(super) const SLOT_SET_INDEX: i128 = 10;

/// The member is not part of the value's fixed shape.
pub(super) const ST_MISSING: i128 = 3;
/// The field is one of a frozen object's (`Object.freeze`, #2623, frozen_mark.rs): not written;
/// the write site throws Node's `TypeError`.
pub(super) const ST_FROZEN: i128 = 5;
/// As [`ST_FROZEN`], of a key the frozen object doesn't have.
pub(super) const ST_FROZEN_ADD: i128 = 9;
/// A key with only a getter: not written; `*v` is the message of Node's `TypeError`, for the write
/// site to throw.
pub(super) const ST_REFUSED: i128 = 10;
/// A function's property that is not writable (`Object.defineProperty`, any_fn_props.rs): not
/// written; the write site throws Node's `TypeError`.
pub(super) const ST_FN_READ_ONLY: i128 = 6;
/// A function's accessor, which has a getter only: as `ST_FN_READ_ONLY`.
pub(super) const ST_FN_GETTER_ONLY: i128 = 7;
/// A definition of a function's property that is not configurable and may not change so.
pub(super) const ST_FN_REDEFINE: i128 = 8;
/// A write in a worker of a property of one of the app's functions (#5423): each worker has its own.
pub(super) const ST_FN_IN_WORKER: i128 = 11;

impl FnLower<'_, '_> {
    /// The body of write glue `g` (module docs) for `ty`.
    pub(super) fn any_set_glue(&mut self, g: Glue, args: &[vir::Local], ty: TyId) {
        self.push_scope(super::ScopeKind::Block);
        match (g, args) {
            (Glue::AnySet, &[d, k, v]) => self.any_set_body(d, k, v, ty),
            (Glue::AnySetIndex, &[d, i, v]) => self.any_set_index_body(d, i, v, ty),
            (Glue::AnyTrySet, &[d, k, v]) => self.any_try_set_body(d, k, v, ty),
            _ => super::ice("write glue with the wrong parameters"),
        }
        self.scopes.pop();
    }

    /// Drop the `any` at `*v` and return `status`.
    pub(super) fn any_set_refuse(&mut self, v: vir::Local, status: i128) {
        let any = self.cx.any_ty();
        let vp = self.any_out(v);
        self.drop_glue(vp, any);
        self.ret_status(status);
    }

    /// The refusal of a write of field `i` of the frozen object of type `ty` at `vp`: one it
    /// doesn't have (an optional field) can't be added.
    fn any_set_refuse_frozen(&mut self, v: vir::Local, vp: &Place, ty: TyId, i: u32) {
        if let Some(there) = self.optional_there(vp, ty, i) {
            let absent = self.new_block();
            self.when(there, absent);
            self.any_set_refuse(v, ST_FROZEN);
            self.switch_to(absent);
            return self.any_set_refuse(v, ST_FROZEN_ADD);
        }
        self.any_set_refuse(v, ST_FROZEN);
    }

    /// `any_set_refuse` with `ST_UNSUPPORTED`, or (`keep`) that status with `*v` left as it is.
    fn any_set_refuse_or_keep(&mut self, v: vir::Local, keep: bool) {
        match keep {
            true => self.ret_status(ST_UNSUPPORTED),
            false => self.any_set_refuse(v, ST_UNSUPPORTED),
        }
    }

    /// The value of type `t` the `any` at `*v` holds (taken from it), checked. In a program that
    /// takes refused writes, one of another type leaves the slot as [`ST_REFUSED`], the message of
    /// its `TypeError` in `*v` (#6622).
    pub(super) fn any_set_value(&mut self, v: vir::Local, t: TyId) -> Operand {
        let any = self.cx.any_ty();
        let vp = self.any_out(v);
        let avt = self.cx.ty(any);
        let tmp = Place::local(self.copy_to_temp(Operand::Copy(vp.clone()), avt));
        if !self.cx.hir.refusals_caught() {
            return self.any_unbox_written(&tmp, t);
        }
        let outer = std::mem::replace(
            &mut self.cast_fail,
            super::any_errors::CastFail {
                msg: Some(vp),
                status: Some(ST_REFUSED),
                written: true,
                ..Default::default()
            },
        );
        let val = self.any_unbox_written(&tmp, t);
        self.cast_fail = outer;
        val
    }

    /// [`Self::any_set_value`] of a type any_fits.rs takes out of the `any` (`fit_only`); a value
    /// that doesn't fit it is refused.
    fn any_set_fit(&mut self, v: vir::Local, t: TyId) -> Operand {
        let vp = self.any_out(v);
        let yes = self.new_block();
        self.when_fits(&vp, t, Fits::Field, yes);
        self.any_set_refuse(v, ST_UNSUPPORTED);
        self.switch_to(yes);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let tmp = Place::local(self.copy_to_temp(Operand::Copy(vp), avt));
        self.fit_value(&tmp, t)
    }

    /// A member, an element or a record value of type `t` that holds only `undefined` or `null`
    /// (`{ m: undefined }`, `m` read from a variable) has no storage: any other value written to
    /// it is refused, not lost. `keep`: a refusal leaves `*v` to the caller.
    fn refuse_kept_nothing(&mut self, v: vir::Local, t: TyId, keep: bool) {
        let vp = self.any_out(v);
        let Some(kept) = self.kept_nothing(&vp, t) else {
            return;
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(kept, yes, no);
        self.switch_to(no);
        self.any_set_refuse_or_keep(v, keep);
        self.switch_to(yes);
    }

    /// The `any` at `p`, taken as a `t` that holds only `undefined` or `null` by a standard
    /// library method (`l.push(5)`): any other value stops with a `TypeError`.
    pub(super) fn stop_unless_nothing(&mut self, p: &Place, from: TyId, t: TyId) {
        let Some(kept) = self.kept_nothing(p, t) else {
            return;
        };
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(kept, yes, no);
        self.switch_to(no);
        self.any_type_error_owning(p, from, t);
        self.switch_to(yes);
    }

    /// Does the `any` at `p` hold the nothing that is all a `t` holds? `None` for another type.
    fn kept_nothing(&mut self, p: &Place, t: TyId) -> Option<Operand> {
        let TyKind::Option(inner, n) = self.cx.kind(t) else {
            return None;
        };
        if !matches!(self.cx.kind(inner), TyKind::Never) {
            return None;
        }
        let tag = self.any_tag_of(Operand::Copy(proj(p, Proj::Field(1))));
        let (op, own) = match n {
            velt_sema::hir::Nothing::Null => (BinOp::Eq, super::any::TAG_NULL),
            velt_sema::hir::Nothing::Undefined => (BinOp::Eq, super::any::TAG_UNDEFINED),
            // Both are below every other tag.
            velt_sema::hir::Nothing::Both => (BinOp::Le, super::any::TAG_NULL),
        };
        let own = super::cint(own as i128, Ty::U64);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(op, tag, own)))
    }

    /// Is `t` an integer type, that or-null, or a union a number becomes an integer in
    /// (`i32 | string`; not `i32 | number`)?
    pub(super) fn integer_number(&mut self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Int(_) => true,
            TyKind::Option(x, _) => self.integer_number(x),
            _ if self.cx.is_union(t) => !self.union_integers(t).is_empty(),
            _ => false,
        }
    }

    /// Store the owned value `val` of type `t` at `p`, dropping the value it replaces (after
    /// the store, so whatever the drop runs sees the new value).
    pub(super) fn any_replace(&mut self, p: Place, val: Operand, t: TyId) {
        let vt = self.cx.ty(t);
        // A field of one literal (`t: "x"`) has no storage: the value it takes is the one it
        // holds (#4982).
        if vt == Ty::Unit {
            return;
        }
        let old = Place::local(self.copy_to_temp(Operand::Copy(p.clone()), vt));
        self.store(p, val);
        self.drop_glue(old, t);
    }

    fn any_set_body(&mut self, data: vir::Local, key: vir::Local, v: vir::Local, ty: TyId) {
        if self.is_proxy(ty) {
            return self.proxy_set_body(data, ProxyKey::Str(key), v, ty);
        }
        if self.fn_props(ty) {
            return self.fn_prop_set(data, key, v, ty);
        }
        if let Some((k, val)) = self.prelude_record(ty) {
            return self.any_set_record(data, key, v, ty, (k, val), false);
        }
        if let TyKind::Array(elem) = self.cx.kind(ty) {
            let next = self.on_key(key, "length");
            self.any_set_array_length(data, v, ty, elem);
            self.switch_to(next);
            return self.any_set_index_text(data, key, v, ty);
        }
        if matches!(self.cx.kind(ty), TyKind::Tuple(_)) {
            return self.any_set_index_text(data, key, v, ty);
        }
        let Some((d, _)) = self.plain_adt(ty) else {
            return self.any_set_refuse(v, ST_UNSUPPORTED);
        };
        // A value struct held by an `any` is a copy: writing it would not reach the original.
        if !(self.cx.is_class(ty) || self.cx.is_object(ty)) {
            return self.any_set_refuse(v, ST_UNSUPPORTED);
        }
        self.any_subclass_dispatch(Glue::AnySet, ty, d, &[data, key, v]);
        let members = self.dyn_members_of(d);
        let readonly: Vec<String> = members
            .iter()
            .filter(|m| m.kind == DynMemberKind::ReadonlyField)
            .map(|m| m.name.clone())
            .collect();
        let fields = self.member_fields(d);
        let vp = self.any_value_place(data, ty);
        // A frozen object's fields are not written (`ST_FROZEN`); its setters still run.
        let frozen = self.frozen_test(&vp, ty);
        for (i, name) in fields.iter().enumerate() {
            if name.starts_with('#') {
                continue;
            }
            let next = self.on_key(key, name);
            let fty = self.cx.member_ty(ty, i as u32);
            let writable = !readonly.contains(name) && self.cx.any_unboxable(fty);
            self.unless_frozen(&frozen, |s| s.any_set_refuse_frozen(v, &vp, ty, i as u32));
            if let Some((cell, value)) = self.cx.cell_field(ty, i as u32) {
                self.any_set_cell(v, &vp, ty, i as u32, (fty, cell, value));
                self.switch_to(next);
                continue;
            }
            if !writable {
                self.any_set_refuse(v, ST_UNSUPPORTED);
            } else {
                self.refuse_kept_nothing(v, fty, false);
                let val = self.any_set_value(v, fty);
                let fp = self.field_place(&vp, ty, i as u32);
                let order = self.order_before_write(&fp, ty, i as u32);
                let there = self.late_before_write(&vp, ty, i as u32);
                // An optional field that keeps "absent" apart (`a?: T`) is present once written.
                if let Some(slot) = self.cx.written_slot(ty, i as u32) {
                    let mut flag = fp.clone();
                    if let Some(crate::vir::Proj::Field(x)) = flag.proj.last_mut() {
                        *x = slot;
                    }
                    self.assign(flag, crate::vir::Rvalue::Use(Self::ctrue()));
                }
                match self.cx.weak_field(ty, i as u32) {
                    // Its slot (weak_fields.rs).
                    Some(_) => self.weak_store(fp, val, fty),
                    None => self.any_replace(fp, val, fty),
                }
                self.order_written(order);
                self.late_written(there, key, (&vp, ty));
                self.ret_status(ST_OK);
            }
            self.switch_to(next);
        }
        let setters: Vec<String> = members
            .iter()
            .filter(|m| m.kind == DynMemberKind::Setter)
            .map(|m| m.name.clone())
            .collect();
        for m in &members {
            if m.kind == DynMemberKind::ReadonlyField || fields.contains(&m.name) {
                continue;
            }
            // A getter whose setter is listed too is handled with the setter.
            if m.kind == DynMemberKind::Getter && setters.contains(&m.name) {
                continue;
            }
            let next = self.on_key(key, &m.name);
            if matches!(m.kind, DynMemberKind::Unsafe | DynMemberKind::UnsafeSetter) {
                self.any_unsafe_member(&m.name);
                self.switch_to(next);
                continue;
            }
            let throwing = m.kind == DynMemberKind::Setter;
            match (m.kind, self.ready_with(ty, m, throwing)) {
                (DynMemberKind::Setter, Some(r)) => {
                    let f = self.cx.fn_def(r.def);
                    let pt = f.params.get(1).map(|p| p.ty);
                    match pt.map(|t| self.cx.subst(t, &r.targs)) {
                        Some(pt) if self.cx.any_unboxable(pt) || self.fit_only(pt) => {
                            self.refuse_kept_nothing(v, pt, false);
                            let val = match self.cx.any_unboxable(pt) {
                                true => self.any_set_value(v, pt),
                                false => self.any_set_fit(v, pt),
                            };
                            let slot = self.param_slot(pt);
                            self.store(slot.clone(), val);
                            let this = self.any_this(data, ty);
                            let any = self.cx.any_ty();
                            match self.slot_catches(r.throws) {
                                // Its error boxed into `*v`, whose value it took, and the slot
                                // returning `ST_THREW` (any_threw.rs; #4127).
                                Some(e) => {
                                    let vp = self.any_out(v);
                                    let args = vec![(slot, pt)];
                                    let res = self.call_catching(e, &vp, vec![], |s| {
                                        s.invoke_ready(&r, this, args)
                                    });
                                    if let Operand::Copy(p) = res {
                                        self.drop_glue(p, r.ret);
                                    }
                                }
                                None => {
                                    let avt = self.cx.ty(any);
                                    let out = Place::local(self.temp(avt));
                                    self.any_invoke(&r, this, vec![(slot, pt)], &out);
                                    self.drop_glue(out, any);
                                }
                            }
                            self.ret_status(ST_OK);
                        }
                        _ => self.any_set_refuse(v, ST_UNSUPPORTED),
                    }
                }
                (DynMemberKind::Getter, _)
                    if self.cx.is_class(ty) || self.literal_accessor(ty, m) =>
                {
                    // Class bodies and modules are strict code: Node throws. An object
                    // literal's getter (its struct may be a class) is `#<Object>`'s.
                    let name = match self.literal_accessor(ty, m) {
                        true => "Object".to_string(),
                        false => self.cx.type_name(m.owner),
                    };
                    // A symbol's key as the program names it.
                    let key = m.name.trim_start_matches('\u{FFFF}');
                    let msg =
                        format!("Cannot set property {key} of #<{name}> which has only a getter");
                    if !self.cx.write_refusals() {
                        self.panic_msg(&format!("TypeError: {msg}"));
                        self.terminate(Terminator::Unreachable);
                        self.switch_to(next);
                        continue;
                    }
                    let any = self.cx.any_ty();
                    let str_ = self.cx.str_ty();
                    let vp = self.any_out(v);
                    self.drop_glue(vp.clone(), any);
                    let msg = self.str_lit(&msg);
                    self.any_box_into(msg, str_, &vp);
                    self.ret_status(ST_REFUSED);
                }
                // A method replaced by a value, and the rest, come later.
                _ => self.any_set_refuse(v, ST_UNSUPPORTED),
            }
            self.switch_to(next);
        }
        // A property `defineProperty` added (any_added_props.rs).
        if self.added_props() {
            self.added_set(data, key, v, ty);
        }
        // Nor is a key added to a frozen object.
        if self.cx.extras_slot(ty).is_none() {
            self.unless_frozen(&frozen, |s| s.any_set_refuse(v, ST_FROZEN_ADD));
        }
        for name in OBJECT_PROTO {
            let next = self.on_key(key, name);
            self.any_set_refuse(v, ST_UNSUPPORTED);
            self.switch_to(next);
        }
        // A key the object has that its type lacks, or a new one, when its type keeps them
        // (extra_keys.rs); where it keeps none, the fixed shape's `TypeError` (#924).
        if self.cx.extras_slot(ty).is_some() {
            return self.extras_set((data, key, v), ty);
        }
        self.any_set_refuse(v, ST_MISSING);
    }

    /// The fields of struct `d` that hold an object literal's accessors as functions (the
    /// getter `get k()` in field `k`, the setter in field `set k`), which sema lists as its
    /// getters and setters (`Program::dyn_members`): through `any` the accessor runs, and the
    /// field is no member of its own (#1538).
    pub(super) fn accessor_fields(&mut self, d: velt_sema::hir::DefId) -> Vec<String> {
        let mut out = vec![];
        for m in self.dyn_members_of(d) {
            match m.kind {
                DynMemberKind::Getter => out.push(m.name),
                DynMemberKind::Setter => out.push(format!("set {}", m.name)),
                _ => {}
            }
        }
        out
    }

    /// Is `m` a getter or setter of an object literal, held as a function in a field of its
    /// struct `owner` (`accessor_fields`)? Such an accessor may throw (the setter
    /// `Object.defineProperty` adds, before the call has run): its error then ends the process
    /// as uncaught (proxy_throws.rs).
    pub(super) fn literal_accessor(&self, owner: TyId, m: &DynMember) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(owner) else {
            return false;
        };
        let held = match m.kind {
            DynMemberKind::Getter => m.name.clone(),
            DynMemberKind::Setter => format!("set {}", m.name),
            _ => return false,
        };
        self.cx.adt_def(d).fields.iter().any(|f| f.name == held)
    }

    /// The names of struct `d`'s fields as members through `any`, in order: a field holding an
    /// accessor (`accessor_fields`) is named `#` first, as a private field is, so it is no member
    /// of its own and the accessor is found instead. So is a private field that a standard
    /// library class declares (as `in` leaves it out, any_has.rs): it is the implementation, not
    /// a property of the JavaScript built-in, and a program that read or replaced it through
    /// `any` could break what the class relies on (an `ArrayBuffer`'s `bytes` and `fixed`, whose
    /// views read their elements without a check of their own). Such a read gives `undefined`
    /// and such a write is one of a property the object does not have.
    pub(super) fn member_fields(&mut self, d: velt_sema::hir::DefId) -> Vec<String> {
        let shadowed = self.accessor_fields(d);
        let std_prefix = match self.std_class(d) {
            true => self.cx.adt_def(d).fields.len(),
            false => self.std_base_fields(d),
        };
        let fields = self.cx.adt_def(d).fields.iter().enumerate();
        let fields: Vec<(String, bool)> = fields
            .map(|(i, f)| (f.name.clone(), f.private && i < std_prefix))
            .collect();
        fields
            .into_iter()
            .map(|(n, internal)| match internal || shadowed.contains(&n) {
                true => format!("#{n}"),
                false => n,
            })
            .collect()
    }

    /// `r[key] = v` on a `Record<string, V>`: its `[RECORD_SET]`. `keep`: a refusal leaves `*v` to
    /// the caller (`Glue::AnyTrySet`, any_try_set.rs) instead of dropping it.
    pub(super) fn any_set_record(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        v: vir::Local,
        ty: TyId,
        (k, val): (TyId, TyId),
        keep: bool,
    ) {
        let Some((d, _)) = self.plain_adt(ty) else {
            return self.any_set_refuse_or_keep(v, keep);
        };
        let set = self.dyn_members_of(d).into_iter().find(|m| {
            m.name == velt_common::std_key!(record_set) && m.kind == DynMemberKind::Method
        });
        let ready = set.and_then(|m| self.ready(ty, &m));
        let str_key = matches!(self.cx.kind(k), TyKind::Str);
        let Some(r) = ready.filter(|_| str_key && self.cx.any_unboxable(val)) else {
            return self.any_set_refuse_or_keep(v, keep);
        };
        self.refuse_kept_nothing(v, val, keep);
        if let Some((_, plain)) = self.record_defined(data, ty) {
            let this = ty::Record::arg(self.any_this(data, ty));
            let k = ty::Str::arg(Operand::Copy(Place::local(key)));
            let x = ty::Any::arg(Operand::Copy(Place::local(v)));
            hooks::record_defined_set(self, [val], this, k, x).emit(self);
            let (p, any) = (self.any_out(v), self.cx.any_ty());
            self.drop_glue(p, any);
            self.ret_status(ST_OK);
            self.switch_to(plain);
        }
        let x = self.any_set_value(v, val);
        let slot = self.param_slot(val);
        self.store(slot.clone(), x);
        let kvt = self.cx.ty(k);
        let kp = self.deref_param(key, k);
        let ks = self.share_value(Operand::Copy(kp), k);
        let kslot = Place::local(self.copy_to_temp(ks, kvt));
        let this = self.any_this(data, ty);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = Place::local(self.temp(avt));
        self.any_invoke(&r, this, vec![(kslot, k), (slot, val)], &out);
        self.drop_glue(out, any);
        self.ret_status(ST_OK);
    }

    /// `a.length = v` on an array: a shorter length drops the elements past it, as in Node; an
    /// invalid length is Node's `RangeError`, and so is one past the most elements an array
    /// holds (`MAX_ARRAY_LEN`, with the limit's message, as the typed `length` setter); a longer
    /// one within it (holes) is not supported yet.
    fn any_set_array_length(&mut self, data: vir::Local, v: vir::Local, ty: TyId, elem: TyId) {
        let f64_ = self.cx.intern(TyKind::Float(velt_sema::hir::FloatTy::F64));
        let n = self.any_set_value(v, f64_);
        let n = self.rvalue_temp(Ty::F64, Rvalue::Use(n));
        let vp = self.any_value_place(data, ty);
        let arr = self.content(&vp, ty);
        let idx = self.rvalue_temp(Ty::U64, Rvalue::Cast(n.clone(), Ty::U64));
        let back = self.rvalue_temp(Ty::F64, Rvalue::Cast(idx.clone(), Ty::F64));
        let whole = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, n));
        let (ok, bad) = (self.new_block(), self.new_block());
        self.branch(whole, ok, bad);
        self.switch_to(bad);
        self.panic_msg("RangeError: Invalid array length");
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let fits = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, idx.clone(), len));
        let (cut, grow) = (self.new_block(), self.new_block());
        self.branch(fits, cut, grow);
        self.switch_to(cut);
        self.truncate(&arr, elem, idx.clone(), false);
        self.ret_status(ST_OK);
        self.switch_to(grow);
        let limit = super::cint(i128::from(crate::MAX_ARRAY_LEN), Ty::U64);
        let within = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, idx, limit));
        let (holes, over) = (self.new_block(), self.new_block());
        self.branch(within, holes, over);
        self.switch_to(over);
        self.panic_msg(crate::ARRAY_LEN_MESSAGE);
        self.terminate(Terminator::Unreachable);
        self.switch_to(holes);
        self.ret_status(ST_UNSUPPORTED);
    }

    /// `a[key] = v` of the array or tuple `ty` with an index as a string, as a proxy's `set` trap and
    /// `for (const k in a)` have it: what the number does. Any other key is refused.
    fn any_set_index_text(&mut self, data: vir::Local, key: vir::Local, v: vir::Local, ty: TyId) {
        let at = |lw: &mut Self, idx: Operand, _| {
            let i = lw.rvalue_temp(Ty::F64, Rvalue::Cast(idx, Ty::F64));
            let arg = |l: vir::Local| Operand::Copy(Place::local(l));
            let st = lw.direct_glue(Glue::AnySetIndex, ty, vec![arg(data), i, arg(v)]);
            lw.terminate(Terminator::Return(st));
        };
        let no_index = |lw: &mut Self| lw.any_set_refuse(v, ST_UNSUPPORTED);
        self.on_index_key(key, super::any_get_builtin::ARRAY_INDEX_MAX, at, no_index);
        self.any_set_refuse(v, ST_UNSUPPORTED);
    }

    fn any_set_index_body(&mut self, data: vir::Local, i: vir::Local, v: vir::Local, ty: TyId) {
        if self.is_proxy(ty) {
            return self.proxy_set_body(data, ProxyKey::Num(i), v, ty);
        }
        // A tuple boxed in a program with tuple views: the `any` holds the tuple itself, so the
        // write reaches it, as in Node. Elsewhere the `any` holds a copy: refused below.
        if let TyKind::Tuple(elems) = self.cx.kind(ty) {
            if !self.cx.boxing.tuple_views.is_empty() && self.cx.boxed(ty) {
                return self.any_set_tuple_index(data, i, v, ty, &elems);
            }
        }
        let TyKind::Array(elem) = self.cx.kind(ty) else {
            // A number key names a field or a kept key of an object (any_index_key.rs), or none of
            // a fixed shape; other values come later.
            let st = if self.plain_adt(ty).is_some() && self.prelude_record(ty).is_none() {
                self.any_index_as_key(Glue::AnySet, (data, i, v), ty);
                let vp = self.any_value_place(data, ty);
                let frozen = self.frozen_test(&vp, ty);
                self.unless_frozen(&frozen, |s| s.any_set_refuse(v, ST_FROZEN_ADD));
                ST_MISSING
            } else {
                ST_UNSUPPORTED
            };
            return self.any_set_refuse(v, st);
        };
        if !self.cx.any_unboxable(elem) {
            return self.any_set_refuse(v, ST_UNSUPPORTED);
        }
        let vp = self.any_value_place(data, ty);
        let arr = self.content(&vp, ty);
        let iv = Operand::Copy(Place::local(i));
        let idx = self.rvalue_temp(Ty::U64, Rvalue::Cast(iv.clone(), Ty::U64));
        let back = self.rvalue_temp(Ty::F64, Rvalue::Cast(idx.clone(), Ty::F64));
        let whole = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, iv));
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let len2 = len.clone();
        let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, idx.clone(), len));
        let (w, yes, no) = (self.new_block(), self.new_block(), self.new_block());
        let w_end = self.new_block();
        self.branch(whole, w, no);
        self.switch_to(w);
        self.branch(inside, yes, w_end);
        self.switch_to(yes);
        self.refuse_kept_nothing(v, elem, false);
        let val = self.any_set_value(v, elem);
        let ep = self.elem_place(&arr, idx.clone(), elem);
        self.any_replace(ep, val, elem);
        self.ret_status(ST_OK);
        // At the end: the array grows by one, as in Node (`Array.prototype.push` through a
        // proxy writes there).
        self.switch_to(w_end);
        let at_end = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, idx, len2));
        let (push, no2) = (self.new_block(), self.new_block());
        self.branch(at_end, push, no2);
        self.switch_to(push);
        self.refuse_kept_nothing(v, elem, false);
        let val = self.any_set_value(v, elem);
        self.push_value(&arr, elem, val);
        self.ret_status(ST_OK);
        // Past the end (Node grows the array, with holes) or not an index (Node adds a
        // property): later.
        self.switch_to(no);
        self.any_set_refuse(v, ST_UNSUPPORTED);
        self.switch_to(no2);
        self.any_set_refuse(v, ST_UNSUPPORTED);
    }
}

impl FnLower<'_, '_> {
    /// `AnySetIndex` of the tuple `ty` (elements `elems`): element `i` replaced by the value
    /// converted to its type (a tuple view's write-back, tuple_view.rs, and `t[i] = v` through
    /// `any`). A tuple has no room past its elements, as an object of a fixed shape has none
    /// for a new property.
    fn any_set_tuple_index(
        &mut self,
        data: vir::Local,
        i: vir::Local,
        v: vir::Local,
        ty: TyId,
        elems: &[TyId],
    ) {
        let vp = self.any_value_place(data, ty);
        let iv = Operand::Copy(Place::local(i));
        let idx = self.rvalue_temp(Ty::U64, Rvalue::Cast(iv.clone(), Ty::U64));
        let back = self.rvalue_temp(Ty::F64, Rvalue::Cast(idx.clone(), Ty::F64));
        let whole = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, iv));
        let (pick, none) = (self.new_block(), self.new_block());
        self.branch(whole, pick, none);
        self.switch_to(pick);
        let blocks: Vec<_> = elems.iter().map(|_| self.new_block()).collect();
        let cases = blocks.iter().enumerate().map(|(k, b)| (k as i128, *b));
        self.terminate(vir::Terminator::Switch {
            value: idx,
            cases: cases.collect(),
            default: none,
        });
        for (k, (&elem, b)) in elems.iter().zip(blocks).enumerate() {
            self.switch_to(b);
            if !self.cx.any_unboxable(elem) {
                self.any_set_refuse(v, ST_UNSUPPORTED);
                continue;
            }
            self.refuse_kept_nothing(v, elem, false);
            let val = self.any_set_value(v, elem);
            let ep = self.field_place(&vp, ty, k as u32);
            self.any_replace(ep, val, elem);
            if self.cx.tuple_view(ty) {
                let bx = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(vp.clone())));
                let at = super::cint(k as i128, Ty::U64);
                self.tuple_view_flush(bx, ty, &super::array_view::ViewFlush::Slots(vec![at]));
            }
            self.ret_status(ST_OK);
        }
        self.switch_to(none);
        self.any_set_refuse(v, ST_MISSING);
    }
}

impl super::Cx<'_> {
    /// Can glue convert an `any` to a value of `t` (`any_unbox`)? The types it boxes
    /// (`any_boxable`), other than `void`.
    pub(super) fn any_unboxable(&self, t: TyId) -> bool {
        !matches!(self.raw_kind(t), TyKind::Unit) && self.any_boxable(t)
    }
}

impl FnLower<'_, '_> {
    /// The value of the union type `ty` (`string | symbol`, boxable member by member,
    /// `Cx::any_boxable`) the `any` at `p` (owned, consumed here) holds: the member whose type
    /// the value has, else a `TypeError` naming the union.
    pub(super) fn any_unbox_union(&mut self, p: &Place, from: TyId, ty: TyId) -> Operand {
        // A record member views an object of another type (union_record_view.rs).
        self.cx.note_inner_records(ty);
        // Kept or refused, a number is (any_number.rs): its members' own conversions aren't.
        let exact = std::mem::take(&mut self.any_write);
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let done = self.new_block();
        let n = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
            _ => 0,
        };
        // A literal member before the others: a `"b"` (`true`) is the `"b"` member of
        // `string | "a" | "b"`, not its `string` one (#5045).
        let literal = |lw: &mut Self, v: u32| matches!(lw.cx.variant_tys(ty, v)[..], [pt] if matches!(lw.cx.kind(pt), TyKind::Literal(_)));
        let mut order: Vec<u32> = (0..n).filter(|&v| literal(self, v)).collect();
        // A member that is a union itself (`T | X` made with a union `T`) after all others: its
        // own conversion finds its member, or stops with the `TypeError`.
        let is_union = |lw: &mut Self, v: u32| matches!(lw.cx.variant_tys(ty, v)[..], [pt] if lw.cx.is_union(pt));
        // An enum's after the plain ones: a number is the `number` member of `Mode | number`.
        let named = |lw: &mut Self, v: u32| matches!(lw.cx.variant_tys(ty, v)[..], [pt] if lw.any_unboxes_enum(pt).is_some());
        let inner = (0..n).find(|&v| is_union(self, v));
        order
            .extend((0..n).filter(|&v| !literal(self, v) && !named(self, v) && !is_union(self, v)));
        order.extend((0..n).filter(|&v| named(self, v)));
        order.extend(inner);
        for v in order {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            // An enum with payloads (std's own): no `any` holds one.
            let enum_def = self.any_unboxes_enum(pt);
            let nested = self.cx.is_union(pt);
            if self.is_enum(pt) && !nested && enum_def.is_none() {
                continue;
            }
            let ok = match self.cx.kind(pt) {
                _ if nested => Operand::Const(vir::Const::Bool(true), Ty::Bool),
                // An enum's members have no descriptor of the enum: the number or string of one.
                _ if enum_def.is_some() => self.any_holds_member(p, pt),
                TyKind::Adt(class, args) if self.cx.is_class(pt) && args.is_empty() => {
                    let tag = self.any_tag_of(desc.clone());
                    let obj = super::cint(super::any::TAG_OBJECT as i128, Ty::U64);
                    let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, obj));
                    let r = Place::local(self.temp(Ty::Bool));
                    let (test, no, join) = (self.new_block(), self.new_block(), self.new_block());
                    self.branch(is_obj, test, no);
                    self.switch_to(test);
                    let t = self.instance_test(p, from, class);
                    self.assign(r.clone(), Rvalue::Use(t));
                    self.goto(join);
                    self.switch_to(no);
                    self.assign(
                        r.clone(),
                        Rvalue::Use(Operand::Const(vir::Const::Bool(false), Ty::Bool)),
                    );
                    self.goto(join);
                    self.switch_to(join);
                    Operand::Copy(r)
                }
                // A literal member (`"a" | "b"`, a key type known per instantiation): the value
                // held is that one.
                TyKind::Literal(l) => self.any_holds_literal_member(p, &l),
                // One that may be missing itself (`R | R[]` at `R = string | undefined`): no value has
                // its descriptor, but its nothing and what it takes do.
                TyKind::Option(..) | TyKind::Unit => self.value_accepts(p, pt),
                _ => {
                    let imp = self.cx.hir.any_impl().unwrap_or(0);
                    let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, pt));
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want))
                }
            };
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(ok, yes, next);
            self.switch_to(yes);
            // A zero-sized member (a literal type) holds nothing: the box is released.
            let val = match self.cx.is_unit(pt) {
                true => {
                    self.drop_glue(p.clone(), from);
                    super::unit()
                }
                false => self.any_unbox(p, from, pt),
            };
            let view = self.cx.view(ty, v);
            let vp = proj(&out, Proj::Cast(view));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(super::cint(v as i128, Ty::U32)),
            );
            if !self.cx.is_unit(pt) {
                self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(val));
            }
            self.goto(done);
            self.switch_to(next);
        }
        if exact {
            self.union_number_exact(p, from, ty, &out, done);
        }
        // An object or array of another type: a view of it as the union's member, or the
        // `TypeError` (any_unbox_slow.rs).
        self.any_unbox_rest(p, from, ty, &out, done);
        self.switch_to(done);
        self.any_write = exact;
        Operand::Copy(out)
    }
}
