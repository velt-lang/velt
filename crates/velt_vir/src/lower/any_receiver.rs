//! The accessors of an object as functions that take their `this` first (#1732, #823): what
//! `Reflect.get(o, k, receiver)` and `Reflect.set` (std/lang/proxy/receiver.velt) call to run a
//! getter or setter of `o` on another object. Slot 21 of a type's `any` table gives them
//! (`Glue::AnyAccessor`), in a program that asks (std's note [`ASKS`]); it is null for a type that
//! declares none, whose properties are then read without a call. An accessor is:
//!
//! - of a class instance, the accessor's method: its `this` must be an instance of the class that
//!   declares it, or a proxy of one (the class is then proxiable, proxy_typed.rs);
//! - of an object literal, the function sema stores for another `this` (velt_sema
//!   `literal_receiver.rs`), which takes any object, or where it has none the literal's own;
//!   `null` for one that doesn't use `this`, which the plain read or write runs.
//!
//! The call is one of a function held as `any`, so another `this` is the `TypeError` of that
//! argument, and what the accessor throws goes where the call's errors go. A built-in's accessor
//! (`Map.size`) is none: it runs on the object that has it.

use velt_sema::hir::{self, DefId, DynMember, DynMemberKind, Nothing, TyId, TyKind};

use super::any::TAG_STRING;
use super::any_member::ST_OK;
use super::glue::Glue;
use super::operand::proj;
use super::{cint, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

pub(super) const SLOT_ACCESSOR: i128 = 21;
/// The lengths of the accessors' names, an integer ([`Cx::accessor_lengths`]): a read of a key of
/// another length makes no call, and the slot before it is not looked at where this is 0.
pub(super) const SLOT_LENGTHS: i128 = 22;

/// The slot's answer that the accessor is there.
const THERE: i128 = 1;

/// std's note that it asks for the functions.
const ASKS: &str = "receiver";
/// The note that a type held as `any` has any, which std reads to ask at all.
pub(super) const SOME: &str = "accessors";

impl Cx<'_> {
    /// Do the `any` tables have the slot (module docs)?
    pub(super) fn asks_accessors(&self) -> bool {
        self.std_used(ASKS)
    }

    /// The entry of `ty`'s `any` table for the slot, `None` for null.
    pub(super) fn accessor_entry(&mut self, ty: TyId) -> Option<(i128, Const)> {
        // A JSON property list reads a getter on the object itself. It needs to
        // know whether there are accessors, but never needs the receiver slot.
        let receiver = self.asks_accessors();
        if !(receiver || self.std_used("jsonKeyList")) || self.accessor_lengths(ty) == 0 {
            return None;
        }
        self.note_std_use(SOME);
        if !receiver {
            return None;
        }
        let f = self.func(Work::Glue(Glue::AnyAccessor, ty));
        Some((SLOT_ACCESSOR, Const::Func(f)))
    }

    /// The word of [`SLOT_LENGTHS`]: bit `n % 64` is set where an accessor of `ty`, or of a class
    /// held as `ty`, has a name of `n` bytes.
    pub(super) fn accessor_lengths(&mut self, ty: TyId) -> u64 {
        let &TyKind::Adt(d, _) = self.raw_kind(ty) else {
            return 0;
        };
        let mut classes = vec![d];
        if self.is_class(ty) && self.has_subclasses(d) {
            classes.extend(self.subclasses(d));
        }
        let mut word = 0;
        for d in classes {
            let members = self.hir.dyn_members().as_ref().and_then(|m| m.get(&d));
            for m in members.into_iter().flatten() {
                if self.program_accessor(m) {
                    word |= match m.name.is_ascii() {
                        true => 1 << (m.name.len() % 64),
                        // (A string's length isn't its bytes; a symbol's name is such a one.)
                        false => u64::MAX,
                    };
                }
            }
        }
        word
    }

    /// Is `m` a getter or setter that is no built-in's?
    fn program_accessor(&self, m: &DynMember) -> bool {
        let std = velt_common::std_modules::CANONICAL_PREFIX;
        matches!(m.kind, DynMemberKind::Getter | DynMemberKind::Setter)
            && match self.raw_kind(m.owner) {
                TyKind::Adt(o, _) => !self.adt_def(*o).name.starts_with(std),
                _ => false,
            }
    }
}

impl FnLower<'_, '_> {
    /// `AnyHasAccessor(x, key, setter)` (a `bool`): whether `key` of the object `x` holds may
    /// name such an accessor, a symbol by its type having any. `AnyAccessor`: the accessor of the string `key`
    /// as a function (module docs), or `undefined`, owned.
    pub(super) fn any_accessor(
        &mut self,
        (x, key, setter): (&hir::Expr, &hir::Expr, &hir::Expr),
        ty: TyId,
    ) -> Operand {
        let ty = self.sub(ty);
        let vt = self.cx.ty(ty);
        let (data, desc) = self.any_receiver(x);
        let kt = self.sub(key.ty);
        let k = self.expr(key);
        let set = self.expr(setter);
        if self.dead() {
            return self.zero_value(vt);
        }
        let kp = self.place_of(k, kt);
        // The key: a string where the `any` holds it, so none is copied for it.
        let part = |i| Operand::Copy(proj(&kp, Proj::Field(i)));
        let out = Place::local(self.temp(vt));
        let lengths = self.dispatch_word(desc.clone(), SLOT_LENGTHS);
        let (string, other) = (self.new_block(), self.new_block());
        let (named, no, done) = (self.new_block(), self.new_block(), self.new_block());
        let tag = self.any_tag_of(part(1));
        let is = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_STRING as i128, Ty::U64));
        let is = self.rvalue_temp(Ty::Bool, is);
        self.branch(is, string, other);
        self.switch_to(string);
        let str_ = self.cx.str_ty();
        let kl = self.copy_to_temp(part(0), Ty::Ptr);
        let text = self.deref_param(kl, str_);
        let n = self.str_len(Operand::Copy(text));
        let n = Rvalue::Binary(BinOp::BitAnd, n, cint(63, Ty::U64));
        let n = self.rvalue_temp(Ty::U64, n);
        let bit = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shr, lengths.clone(), n));
        let bit = Rvalue::Binary(BinOp::BitAnd, bit, cint(1, Ty::U64));
        let bit = self.rvalue_temp(Ty::U64, bit);
        let may = Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64));
        let may = self.rvalue_temp(Ty::Bool, may);
        self.branch(may, named, no);
        self.switch_to(named);
        let asks = vt == Ty::Bool;
        let to = match asks {
            true => cint(0, Ty::Ptr),
            false => self.addr(out.clone()),
        };
        let args = vec![data, part(0), set, to];
        let params = vec![Ty::Ptr, Ty::Ptr, Ty::Bool, Ty::Ptr];
        let st = self.any_slot(desc, SLOT_ACCESSOR, args, params);
        if asks {
            let there = Rvalue::Binary(BinOp::Eq, st, cint(THERE, Ty::U8));
            self.assign(out.clone(), there);
        }
        self.goto(done);
        for at in [other, no] {
            self.switch_to(at);
            if asks {
                let there = match at == other {
                    true => Rvalue::Binary(BinOp::Ne, lengths.clone(), cint(0, Ty::U64)),
                    false => Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
                };
                self.assign(out.clone(), there);
            } else {
                self.any_nothing_into(Nothing::Undefined, &out);
            }
            self.goto(done);
        }
        self.switch_to(done);
        match asks {
            true => Operand::Copy(out),
            false => self.own_value(Operand::Copy(out), ty),
        }
    }

    /// The body of `Glue::AnyAccessor` for `ty`: `(data, key: *string, setter: bool, out: *any)`; with
    /// a null `out` only the answer, [`THERE`] or 0.
    pub(super) fn any_accessor_body(
        &mut self,
        (data, key, setter, out): (vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let Some((d, _)) = self.plain_adt(ty) else {
            super::ice("the accessors of a type that is no object's")
        };
        self.any_subclass_dispatch(Glue::AnyAccessor, ty, d, &[data, key, setter, out]);
        let asks = Rvalue::Binary(
            BinOp::Eq,
            Operand::Copy(Place::local(out)),
            cint(0, Ty::Ptr),
        );
        let asks = self.rvalue_temp(Ty::Bool, asks);
        let outp = self.any_out(out);
        let (set, get) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(setter)), set, get);
        let members = self.dyn_members_of(d);
        for (at, kind) in [(set, DynMemberKind::Setter), (get, DynMemberKind::Getter)] {
            self.switch_to(at);
            for m in members.iter().filter(|m| m.kind == kind) {
                if !self.cx.program_accessor(m) {
                    continue;
                }
                let next = self.on_key(key, &m.name);
                let (answer, give) = (self.new_block(), self.new_block());
                self.branch(asks.clone(), answer, give);
                self.switch_to(answer);
                self.ret_status(THERE);
                self.switch_to(give);
                if !self.accessor_into((data, ty, d), m, &outp) {
                    self.any_nothing_into(Nothing::Undefined, &outp);
                }
                self.ret_status(ST_OK);
                self.switch_to(next);
            }
            let (answer, give) = (self.new_block(), self.new_block());
            self.branch(asks.clone(), answer, give);
            self.switch_to(answer);
            self.ret_status(ST_OK);
            self.switch_to(give);
            self.any_nothing_into(Nothing::Undefined, &outp);
            self.ret_status(ST_OK);
        }
    }

    /// The accessor `m` of the object at `data`, as a function, into `out`. `false`: it can't be one.
    fn accessor_into(
        &mut self,
        (data, ty, d): (vir::Local, TyId, DefId),
        m: &DynMember,
        out: &Place,
    ) -> bool {
        let (hidden, held) = match m.kind {
            DynMemberKind::Getter => (format!("#get {}", m.name), m.name.clone()),
            _ => (format!("#set {}", m.name), format!("set {}", m.name)),
        };
        let fields = &self.cx.adt_def(d).fields;
        let field = |n: &str| fields.iter().position(|f| f.name == n);
        let Some(i) = field(&hidden).or_else(|| field(&held)) else {
            let r = self.ready_with(ty, m, true);
            return r.is_some_and(|r| self.accessor_method_into((r.def, &r.targs), out));
        };
        let fty = self.cx.member_ty(ty, i as u32);
        let own = usize::from(m.kind == DynMemberKind::Setter);
        let takes_this = matches!(self.cx.kind(fty), TyKind::FnPtr { params, .. }
            if params.len() > own);
        if !takes_this {
            self.any_nothing_into(Nothing::Null, out);
            return true;
        }
        let vp = self.any_value_place(data, ty);
        let fp = self.field_place(&vp, ty, i as u32);
        let f = self.share_value(Operand::Copy(fp), fty);
        self.any_box_into(f, fty, out);
        true
    }

    /// The accessor `def<targs>` of a class as a function value, `this` its first parameter, into
    /// `out`. `false`: it can't be one.
    fn accessor_method_into(&mut self, (def, targs): (DefId, &[TyId]), out: &Place) -> bool {
        let f = self.cx.fn_def(def);
        let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
        let this = params.first().map(|&t| self.cx.subst(t, targs));
        let Some(this) = this.filter(|&t| self.cx.is_class(t)) else {
            return false;
        };
        // A proxy may be its `this`.
        self.cx.facts.proxy_targets.insert(this);
        let throws = match self.cx.type_throws(def, targs) {
            Some(e) => e,
            None => self.cx.intern(TyKind::Never),
        };
        let (ret, _) = self.cx.call_sig(def, targs);
        let params = params.into_iter().map(|t| self.cx.subst(t, targs));
        let params = params.collect();
        let fty = self.cx.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        });
        // In the form of every value of its type, whether this one throws or not.
        let fty = self.sub(fty);
        let v = self.fn_ref(def, targs, fty);
        self.any_box_into(v, fty, out);
        true
    }
}
