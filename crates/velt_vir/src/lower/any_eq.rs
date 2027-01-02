//! `===`, `==` and key comparison of `any` / `unknown` values (issue #924; module docs of
//! any.rs for the descriptor). Two values of one type compare with the type's own `===`
//! (descriptor slot `AnySame`); an object seen through two static types is itself; numbers of
//! two widths compare by value. Generic code over `T = any` (`indexOf`, `===` in a generic
//! function) compares the same way (`same_values` / `eq_values`), and `Set` / `Map` keys
//! compare by SameValueZero (`NaN` is itself, `-0` is `0`) and hash with descriptor slot
//! `AnyHash`, which agrees: numbers hash their value as a float, strings their text, objects
//! their identity. Comparing two `any`s that may both hold objects (not a literal or a
//! primitive made dynamic), and every key comparison, records a fact that counts the object
//! types converted to dynamic types (`Cx::note_dyn_identity`): an object is then itself in
//! every `any` it is converted to (#1256), not a copy per conversion.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::{
    SLOT_HASH, SLOT_NUMBER, SLOT_SAME, TAG_BOOLEAN, TAG_FUNCTION, TAG_NULL, TAG_NUMBER, TAG_OBJECT,
    TAG_STRING,
};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Is `e` the literal `null` or `undefined` made dynamic?
pub(super) fn nothing_lit(e: &hir::Expr) -> bool {
    match &e.kind {
        hir::ExprKind::Lit(hir::Lit::Null) => true,
        hir::ExprKind::ToDyn { expr, .. } => nothing_lit(expr),
        _ => false,
    }
}

/// How two `any`s compare.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AnyCmp {
    /// `===`.
    Strict,
    /// `==`.
    Loose,
    /// SameValueZero (`Set` / `Map` keys, `includes`-style lookups).
    Key,
    /// SameValue (`Object.is`).
    Value,
}

/// The `mode` argument of descriptor slot `AnySame` (any.rs): how a type whose `===` compares
/// numbers inside it (a C struct's content) compares them.
const ANY_SAME_STRICT: i128 = 0;
const ANY_SAME_KEY: i128 = 1;
const ANY_SAME_VALUE: i128 = 2;

impl FnLower<'_, '_> {
    /// `a === b` (`loose`: `a == b`) of two `any`s.
    pub(super) fn any_eq(&mut self, a: &hir::Expr, b: &hir::Expr, loose: bool) -> Operand {
        let (ta, tb) = (self.sub(a.ty), self.sub(b.ty));
        if !self.primitive_operand(a) && !self.primitive_operand(b) {
            self.cx.note_any_identity();
        }
        // A boolean, string, symbol or `null` converted to `any` only for the compare: no box
        // (any_eq_unboxed.rs).
        if let Some(r) = (!loose).then(|| self.any_strict_eq_unboxed(a, b)).flatten() {
            return r;
        }
        if let Some(r) = loose.then(|| self.any_is_nothing(a, b)).flatten() {
            return r;
        }
        // `a` is read before `b` runs (`flag === flip()` where `flip` assigns `flag`): held
        // against what `b` may change, as `two_places` holds a typed comparison's operand.
        let later = self.later_of(b);
        let va = self.expr_held_compared(a, later);
        let vb = self.expr(b);
        let (da, xa) = self.any_parts(va, ta);
        let (db, xb) = self.any_parts(vb, tb);
        let cmp = if loose { AnyCmp::Loose } else { AnyCmp::Strict };
        self.any_compare(&da, &xa, &db, &xb, cmp, true)
    }

    /// `a == b` of two `any`s, one of them `null` or `undefined` as written: the tag of the other
    /// says it, as it does for `===` (any_eq_unboxed.rs). `None` for two others.
    fn any_is_nothing(&mut self, a: &hir::Expr, b: &hir::Expr) -> Option<Operand> {
        let other = match (nothing_lit(a), nothing_lit(b)) {
            (_, true) => a,
            (true, false) => b,
            (false, false) => return None,
        };
        let ty = self.sub(other.ty);
        let v = self.expr(other);
        if self.dead() {
            return Some(Operand::Const(Const::Bool(false), Ty::Bool));
        }
        let (_, desc) = self.any_parts(v, ty);
        let tag = self.any_tag_of(desc);
        let null = cint(TAG_NULL as i128, Ty::U64);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag, null)))
    }

    /// Is the `any` operand `e` a literal or a primitive made dynamic (`x === undefined`,
    /// `k === "a"`), which never compares two objects?
    fn primitive_operand(&mut self, e: &hir::Expr) -> bool {
        match &e.kind {
            hir::ExprKind::Lit(_) => true,
            hir::ExprKind::ToDyn { expr, .. } => {
                let t = self.sub(expr.ty);
                self.primitive_operand(expr) || self.primitive_ty(t)
            }
            _ => false,
        }
    }

    /// Does a value of `t` hold no object (booleans, numbers, strings, `void`, or-null)?
    fn primitive_ty(&self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit => true,
            TyKind::Never | TyKind::Literal(_) => true,
            TyKind::Option(x, _) => self.primitive_ty(x),
            _ => false,
        }
    }

    /// `===` (or SameValueZero, SameValue: `cmp`) of the `any`s at two places: generic code over
    /// `any`.
    pub(super) fn any_same_places(&mut self, a: &Place, b: &Place, cmp: AnyCmp) -> Operand {
        self.cx.note_any_identity();
        let da = Operand::Copy(proj(a, Proj::Field(0)));
        let xa = Operand::Copy(proj(a, Proj::Field(1)));
        let db = Operand::Copy(proj(b, Proj::Field(0)));
        let xb = Operand::Copy(proj(b, Proj::Field(1)));
        self.any_compare(&da, &xa, &db, &xb, cmp, false)
    }

    /// `==` of the `any`s at `a` and `b` (Bool operand).
    pub(super) fn any_loose_places(&mut self, a: &Place, b: &Place) -> Operand {
        self.cx.note_any_identity();
        let da = Operand::Copy(proj(a, Proj::Field(0)));
        let xa = Operand::Copy(proj(a, Proj::Field(1)));
        let db = Operand::Copy(proj(b, Proj::Field(0)));
        let xb = Operand::Copy(proj(b, Proj::Field(1)));
        self.any_compare(&da, &xa, &db, &xb, AnyCmp::Loose, true)
    }

    /// Hash of the `any` at `place`, agreeing with SameValueZero (U64 operand); with a `secret` other than
    /// 0, by it if the value has a hash of its own by it.
    pub(super) fn any_hash(&mut self, place: &Place, secret: Operand) -> Operand {
        self.cx.note_any_identity();
        let data = Operand::Copy(proj(place, Proj::Field(0)));
        let desc = Operand::Copy(proj(place, Proj::Field(1)));
        self.hash_unless_zero(desc.clone(), cint(0, Ty::U64), |cx| {
            cx.hash_slot_call(desc, SLOT_HASH, data, secret)
        })
    }

    /// The hash of the value at the data pointer `data`, by a map's `secret` where that is not 0, from the
    /// function in slot `slot` of its table (`Glue::AnyHash`, `Glue::DataBitsHash`).
    pub(super) fn hash_slot_call(
        &mut self,
        table: Operand,
        slot: i128,
        data: Operand,
        secret: Operand,
    ) -> Operand {
        let f = self.dispatch(table, slot);
        let callee = vir::Callee::ptr(f, vec![Ty::Ptr, Ty::U64], Ty::U64);
        let out = Place::local(self.temp(Ty::U64));
        self.call(callee, vec![data, secret], Some(out.clone()), false);
        Operand::Copy(out)
    }

    /// `AnyHash` of a value of concrete type `ty` at the data pointer `data`.
    pub(super) fn any_hash_body(&mut self, data: vir::Local, secret: Operand, ty: TyId) {
        let zero = cint(0, Ty::U64);
        // A prototype: what it names, agreeing with `AnySame` (any_array_proto.rs).
        if let Some(tag) = self.prototype_tag(data, ty) {
            let h = self.str_hash(tag);
            self.terminate(Terminator::Return(h));
            return;
        }
        self.any_own_hash(data, secret, ty);
        let h = match self.cx.kind(ty) {
            // `null` and `undefined` are each one value.
            TyKind::Option(..) | TyKind::Unit => zero,
            TyKind::Bool => {
                let p = self.deref_param(data, ty);
                self.cast_to(Operand::Copy(p), Ty::Bool, Ty::U64)
            }
            // Numbers of every width hash as the `f64` they equal (`1` as `i32` is `1.0`), which
            // `number_key_hash` hashes as the integer it holds, or else as its bits.
            TyKind::Int(_) | TyKind::Float(_) => {
                let p = self.deref_param(data, ty);
                let f = match self.cx.kind(ty) {
                    TyKind::Float(_) => self.float_as_f64(Operand::Copy(p), ty),
                    _ => {
                        let vt = self.cx.ty(ty);
                        self.cast_to(Operand::Copy(p), vt, Ty::F64)
                    }
                };
                self.number_key_hash(f, Ty::F64)
            }
            TyKind::Str => self.str_hash(Operand::Copy(Place::local(data))),
            // A `struct` value: its content, agreeing with `AnySame` (#641). A C struct's is
            // below, by its number rules.
            _ if self.cx.value_struct(ty) && !self.cx.c_struct(ty) => {
                self.data_bits_hash(data, zero, ty)
            }
            // A function or interface value: its identity.
            _ if self.cx.is_fn_or_dyn(ty) => {
                let p = self.deref_param(data, ty);
                self.hash_value(&p, ty)
            }
            // A C struct: its content, agreeing with `AnySame` (any.rs).
            _ if self.cx.c_struct(ty) => {
                let p = self.deref_param(data, ty);
                self.hash_value(&p, ty)
            }
            // A bigint: its value, agreeing with `AnySame` (any.rs, bigint_eq.rs).
            _ if self.is_bigint(ty) => self.bigint_hash(&Place::local(data), ty),
            // A `ThisFn`: agreeing with its `AnySame` (literal_method.rs).
            _ if self.cx.is_this_fn(ty) => match self.this_fn_hash(data, ty) {
                Some(h) => self.pointer_hash(h),
                None => zero,
            },
            // An object: its pointer (a class object, a counted box, or the `any`'s own box).
            _ if self.cx.is_class(ty) || self.cx.boxed(ty) || self.cx.is_object(ty) => {
                let x = self.cast_to(Operand::Copy(Place::local(data)), Ty::Ptr, Ty::U64);
                self.pointer_hash(x)
            }
            _ => {
                let p = self.deref_param(data, ty);
                self.hash_value(&p, ty)
            }
        };
        self.terminate(Terminator::Return(h));
    }

    /// The start of `AnyHash` of a type whose values have a hash of their own by a map's secret: that one,
    /// where `secret` is not 0.
    fn any_own_hash(&mut self, data: vir::Local, secret: Operand, ty: TyId) {
        let content = self.cx.value_struct(ty) || self.cx.c_struct(ty) || self.is_bigint(ty);
        // What is hashed by its identity, or is one value.
        let other = matches!(self.cx.kind(ty), TyKind::Option(..) | TyKind::Unit)
            || self.cx.is_fn_or_dyn(ty)
            || self.cx.is_this_fn(ty)
            || !content && (self.cx.is_class(ty) || self.cx.boxed(ty) || self.cx.is_object(ty));
        if other || !self.own_hash_by_secret(ty) {
            return;
        }
        self.unless_known(secret.clone(), |cx| match cx.cx.kind(ty) {
            TyKind::Str => cx.str_hash_by_secret(Operand::Copy(Place::local(data)), secret),
            _ if cx.cx.value_struct(ty) && !cx.cx.c_struct(ty) => {
                cx.data_bits_hash(data, secret, ty)
            }
            _ if cx.is_bigint(ty) => cx.bigint_hash_by(&Place::local(data), ty, secret),
            _ => {
                let p = cx.deref_param(data, ty);
                cx.hash_by_secret(&p, ty, secret)
            }
        });
    }

    /// Returns `hash()` where `secret` is not 0.
    pub(super) fn unless_known(
        &mut self,
        secret: Operand,
        hash: impl FnOnce(&mut Self) -> Operand,
    ) {
        let (by, known) = (self.new_block(), self.new_block());
        let given = Rvalue::Binary(BinOp::Ne, secret, cint(0, Ty::U64));
        let given = self.rvalue_temp(Ty::Bool, given);
        self.branch(given, by, known);
        self.switch_to(by);
        let h = hash(self);
        self.terminate(Terminator::Return(h));
        self.switch_to(known);
    }

    /// `AnySame` of two C structs (data pointers `a`, `b`): their content, with the numbers in it
    /// compared as `mode` asks (`Glue::Same`, `Glue::KeySame` or `Glue::SameValue`, as same.rs
    /// `same_glue` picks them), so `Set<any>` and `Object.is` agree with the struct's own type.
    pub(super) fn any_c_struct_same(
        &mut self,
        a: vir::Local,
        b: vir::Local,
        mode: vir::Local,
        ty: TyId,
    ) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let done = self.new_block();
        let args = vec![
            Operand::Copy(Place::local(a)),
            Operand::Copy(Place::local(b)),
        ];
        for (m, g) in [
            (ANY_SAME_KEY, super::Glue::KeySame),
            (ANY_SAME_VALUE, super::Glue::SameValue),
        ] {
            let is = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(
                    BinOp::Eq,
                    Operand::Copy(Place::local(mode)),
                    cint(m, Ty::U8),
                ),
            );
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let r = self.call_glue(g, ty, args.clone());
            self.assign(out.clone(), Rvalue::Use(r));
            self.goto(done);
            self.switch_to(no);
        }
        let r = self.call_glue(super::Glue::Same, ty, args);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    pub(super) fn any_compare(
        &mut self,
        da: &Operand,
        xa: &Operand,
        db: &Operand,
        xb: &Operand,
        cmp: AnyCmp,
        objects: bool,
    ) -> Operand {
        let loose = cmp == AnyCmp::Loose;
        let (da, xa, db, xb) = (da.clone(), xa.clone(), db.clone(), xb.clone());
        let out = Place::local(self.temp(Ty::Bool));
        let done = self.new_block();
        let set = |lw: &mut Self, v: Operand| {
            lw.assign(out.clone(), Rvalue::Use(v));
            lw.goto(done);
        };
        if matches!(cmp, AnyCmp::Key | AnyCmp::Value) {
            // Two numbers (of any widths): SameValueZero, or SameValue (`Object.is`).
            let ta = self.any_tag_of(xa.clone());
            let tb = self.any_tag_of(xb.clone());
            let num = cint(TAG_NUMBER as i128, Ty::U64);
            let a_num = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ta, num.clone()));
            let b_num = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tb, num));
            let both = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, a_num, b_num));
            let (nums_bb, rest_bb) = (self.new_block(), self.new_block());
            self.branch(both, nums_bb, rest_bb);
            self.switch_to(nums_bb);
            let x = self.any_slot_call(xa.clone(), SLOT_NUMBER, vec![da.clone()], Ty::F64);
            let y = self.any_slot_call(xb.clone(), SLOT_NUMBER, vec![db.clone()], Ty::F64);
            let r = match cmp {
                AnyCmp::Value => self.same_value(x, y, Ty::F64),
                _ => self.same_value_zero(x, y),
            };
            set(self, r);
            self.switch_to(rest_bb);
        }
        // The same type: the type's own `===`.
        let same_ty = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, xa.clone(), xb.clone()));
        let (same_bb, other_bb) = (self.new_block(), self.new_block());
        self.branch(same_ty, same_bb, other_bb);
        self.switch_to(same_bb);
        let mode = match cmp {
            AnyCmp::Key => ANY_SAME_KEY,
            AnyCmp::Value => ANY_SAME_VALUE,
            AnyCmp::Strict | AnyCmp::Loose => ANY_SAME_STRICT,
        };
        let r = {
            let target = self.dispatch(xa.clone(), SLOT_SAME);
            let out = Place::local(self.temp(Ty::Bool));
            let callee = vir::Callee::ptr(target, vec![Ty::Ptr, Ty::Ptr, Ty::U8], Ty::Bool);
            let args = vec![da.clone(), db.clone(), cint(mode, Ty::U8)];
            self.call(callee, args, Some(out.clone()), false);
            Operand::Copy(out)
        };
        set(self, r);
        // Different types: one object seen through two static types (a class and its base,
        // an interface value) is itself; numbers of two widths compare by value; `==` also
        // converts.
        self.switch_to(other_bb);
        // Two function types: the functions they lead to (closure/fn_wrappers.rs).
        if self.cx.boxing.fn_wrappers.get() {
            let fns = self.any_both_fns(&xa, &xb);
            let (fns_bb, more_bb) = (self.new_block(), self.new_block());
            self.branch(fns, fns_bb, more_bb);
            self.switch_to(fns_bb);
            let r = self.fn_values_same(&da, &db);
            set(self, r);
            self.switch_to(more_bb);
        }
        let tag_a = self.any_tag_of(xa.clone());
        let tag_b = self.any_tag_of(xb.clone());
        if self.cx.boxing.any_never_calls.get() {
            // Two functions: one with properties seen through two types is the one box
            // (any_unbox_slow/never_call.rs), and no other two values share one.
            let fun = cint(TAG_FUNCTION as i128, Ty::U64);
            let a_fn = Rvalue::Binary(BinOp::Eq, tag_a.clone(), fun);
            let a_fn = self.rvalue_temp(Ty::Bool, a_fn);
            let same = Rvalue::Binary(BinOp::Eq, da.clone(), db.clone());
            let same = self.rvalue_temp(Ty::Bool, same);
            let one = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, a_fn, same));
            let (one_bb, more_bb) = (self.new_block(), self.new_block());
            self.branch(one, one_bb, more_bb);
            self.switch_to(one_bb);
            set(self, Operand::Const(Const::Bool(true), Ty::Bool));
            self.switch_to(more_bb);
        }
        let obj = cint(TAG_OBJECT as i128, Ty::U64);
        let a_obj = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, tag_a.clone(), obj.clone()),
        );
        let b_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag_b.clone(), obj));
        let objs = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::BitAnd, a_obj.clone(), b_obj.clone()),
        );
        let (objs_bb, not_objs_bb) = (self.new_block(), self.new_block());
        self.branch(objs, objs_bb, not_objs_bb);
        self.switch_to(objs_bb);
        // A bigint (an object here) `==` an object: the object's `ToPrimitive`, compared with
        // the bigint by value (`2n == [2]`, `anyLooseEq`).
        if let Some(big) = (loose && objects)
            .then(|| self.either_bigint(&xa, &xb))
            .flatten()
        {
            let (big_bb, plain_bb) = (self.new_block(), self.new_block());
            self.branch(big, big_bb, plain_bb);
            self.switch_to(big_bb);
            let (pa, pb) = (self.any_from_parts(&da, &xa), self.any_from_parts(&db, &xb));
            let r = self.any_loose_object(&pa, &pb);
            set(self, r);
            self.switch_to(plain_bb);
        }
        if self.cx.boxing.any_promise_types.get() {
            // Two promise types (a cast's and the promise it converts, any_promise_cast.rs):
            // the promises each holder stands for (their identity, `schedFutId`).
            let both = self.any_both_promises(&xa, &xb);
            let (promises_bb, plain_bb) = (self.new_block(), self.new_block());
            self.branch(both, promises_bb, plain_bb);
            self.switch_to(promises_bb);
            let r = self.any_promises_same(&da, &db);
            set(self, r);
            self.switch_to(plain_bb);
        }
        let r = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, da.clone(), db.clone()));
        set(self, r);
        self.switch_to(not_objs_bb);
        let num = cint(TAG_NUMBER as i128, Ty::U64);
        let a_num = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, tag_a.clone(), num.clone()),
        );
        let b_num = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag_b.clone(), num));
        let both = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, a_num, b_num));
        let (nums_bb, rest_bb) = (self.new_block(), self.new_block());
        self.branch(both, nums_bb, rest_bb);
        self.switch_to(nums_bb);
        let r = self.any_numbers_equal(&da, &xa, &db, &xb);
        set(self, r);
        self.switch_to(rest_bb);
        if !loose {
            set(self, Operand::Const(Const::Bool(false), Ty::Bool));
        } else {
            // `null == undefined`; a nothing equals nothing else.
            let one = cint(TAG_NULL as i128, Ty::U64);
            let a_nil = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Le, tag_a.clone(), one.clone()),
            );
            let b_nil = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag_b.clone(), one));
            let any_nil = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::BitOr, a_nil.clone(), b_nil.clone()),
            );
            let (nil_bb, prim_bb) = (self.new_block(), self.new_block());
            self.branch(any_nil, nil_bb, prim_bb);
            self.switch_to(nil_bb);
            let r = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, a_nil, b_nil));
            set(self, r);
            // Booleans, numbers and strings of different types: compared as numbers.
            self.switch_to(prim_bb);
            if !objects {
                // `x == null`: one side is a nothing, the other isn't, so they differ. No
                // `ToNumber` either (a string's entry is made only where one is needed).
                set(self, Operand::Const(Const::Bool(false), Ty::Bool));
                self.switch_to(done);
                return Operand::Copy(out);
            }
            let a_p = self.any_tag_primitive(&tag_a);
            let b_p = self.any_tag_primitive(&tag_b);
            let prims = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::BitAnd, a_p.clone(), b_p.clone()),
            );
            let (conv_bb, no_bb) = (self.new_block(), self.new_block());
            self.branch(prims, conv_bb, no_bb);
            self.switch_to(conv_bb);
            // A string compared with a number or a boolean: its `ToNumber` entry (`any_entries`).
            self.cx.note_any_number();
            let r = self.any_numbers_equal(&da, &xa, &db, &xb);
            set(self, r);
            // An object and a boolean, number or string: the object's `ToPrimitive` compared
            // loosely (`[] == 0` is `true`), the hook `anyLooseEq`. A function's
            // `ToPrimitive` is its source text, which is never a number or a boolean: `false`.
            self.switch_to(no_bb);
            if !objects {
                set(self, Operand::Const(Const::Bool(false), Ty::Bool));
                self.switch_to(done);
                return Operand::Copy(out);
            }
            let a_case = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, a_obj, b_p));
            let b_case = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, b_obj, a_p));
            let mixed = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, a_case, b_case));
            let (mixed_bb, false_bb) = (self.new_block(), self.new_block());
            self.branch(mixed, mixed_bb, false_bb);
            self.switch_to(mixed_bb);
            // The operands go in places of their own only here: the other arms read them as
            // parts, which keeps them out of memory.
            let pa = self.any_from_parts(&da, &xa);
            let pb = self.any_from_parts(&db, &xb);
            let r = self.any_loose_object(&pa, &pb);
            set(self, r);
            self.switch_to(false_bb);
            set(self, Operand::Const(Const::Bool(false), Ty::Bool));
        }
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// A place holding the `any` with data pointer `data` and descriptor `desc` (borrowed).
    pub(super) fn any_from_parts(&mut self, data: &Operand, desc: &Operand) -> Place {
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let p = Place::local(self.temp(vt));
        self.assign(proj(&p, Proj::Field(0)), Rvalue::Use(data.clone()));
        self.assign(proj(&p, Proj::Field(1)), Rvalue::Use(desc.clone()));
        p
    }

    /// `anyLooseEq(a, b, at)` of the `any`s at `a` and `b` (borrowed), one an object and the
    /// other a boolean, number or string; `at` is this location (the prelude's stops report it).
    fn any_loose_object(&mut self, a: &Place, b: &Place) -> Operand {
        let at = self.site_text();
        let a = ty::Any::arg(self.addr(a.clone()));
        let b = ty::Any::arg(self.addr(b.clone()));
        let at = ty::Str::arg(at);
        hooks::any_loose_eq(self, a, b, at).emit_fault(self)
    }

    /// Is `tag` a boolean, number or string?
    fn any_tag_primitive(&mut self, tag: &Operand) -> Operand {
        let lo = cint(TAG_BOOLEAN as i128, Ty::U64);
        let hi = cint(TAG_STRING as i128, Ty::U64);
        let ge = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ge, tag.clone(), lo));
        let le = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag.clone(), hi));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, ge, le))
    }

    fn any_numbers_equal(
        &mut self,
        da: &Operand,
        xa: &Operand,
        db: &Operand,
        xb: &Operand,
    ) -> Operand {
        let x = self.any_slot_call(xa.clone(), SLOT_NUMBER, vec![da.clone()], Ty::F64);
        let y = self.any_slot_call(xb.clone(), SLOT_NUMBER, vec![db.clone()], Ty::F64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
    }
}
