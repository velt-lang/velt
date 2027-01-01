//! Structural equality of `==` on aggregates (`Glue::Eq`), the parts the comparisons of
//! same.rs compare by content, and the hash of `Map` and `Set` keys (`Intrinsic::Hash`).
//! (`deepEqual`, `assertEq` and `toEqual` are generated in Velt: std/lang/equal.) Structural
//! equality compares class objects, interface values and function values by identity (JS
//! reference semantics: an interface value by its data pointer, a function value by its code
//! and environment), everything else by content. The hash agrees with the key comparison, `Intrinsic::KeyEq` (same.rs): objects (class
//! instances, object types, arrays, interface and function values, promises) hash their identity, a type
//! declared with `struct` its fields, the rest by value. A key of one word hashes as hash_words.rs
//! says (an integer as itself, other words mixed); hashes combine parts FxHash-style: `h = (rotl(h, 5) ^ part) * 0x517cc1b727220a95`;
//! strings hash their bytes with std's `strHash` (std/lang/hooks/str_key.velt). Values that may hold themselves compare
//! under a cycle guard (eq_cycles.rs).
//!
//! `Intrinsic::KeyEq` compares floats with JS's SameValueZero, as JS compares `Map` keys: `NaN`
//! equals itself and `0` equals `-0`. The hash agrees: it hashes `-0` as `0` and every `NaN`
//! alike. `==` keeps IEEE comparison, so the glue it calls (`Glue::KeySame`, built in
//! `key_mode`) is separate from `==`'s (`Glue::Eq` / `Glue::Same`).

use velt_sema::hir::{TyId, TyKind};

use super::Glue;
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

const FX_K: i128 = 0x517c_c1b7_2722_0a95;

impl FnLower<'_, '_> {
    /// The equality glue for the current mode.
    fn eq_glue(&self) -> Glue {
        if self.bits_mode {
            return Glue::BitsEq;
        }
        if self.value_mode {
            return Glue::SameValue;
        }
        match (self.same_mode, self.key_mode) {
            (true, false) => Glue::Same,
            (true, true) => Glue::KeySame,
            // `key_mode` is set only with `same_mode` (same.rs `key_same_values`).
            (false, _) => Glue::Eq,
        }
    }

    /// SameValueZero of two floats: `x == y || (x != x && y != y)`.
    pub(in crate::lower) fn same_value_zero(&mut self, x: Operand, y: Operand) -> Operand {
        let eq = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x.clone(), y.clone()));
        let nx = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, x.clone(), x));
        let ny = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, y.clone(), y));
        let nans = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, nx, ny));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, eq, nans))
    }

    /// SameValue of two floats (`Object.is`): `bits(x) == bits(y)` (one value; `0` and `-0`
    /// differ), or both `NaN` (which may differ in their payload bits).
    pub(in crate::lower) fn same_value(&mut self, x: Operand, y: Operand, vt: Ty) -> Operand {
        let (bx, by) = (
            self.float_bits(x.clone(), vt),
            self.float_bits(y.clone(), vt),
        );
        let equal = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, bx, by));
        let nx = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, x.clone(), x));
        let ny = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, y.clone(), y));
        let nans = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, nx, ny));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, equal, nans))
    }

    /// `a == b` for values of concrete type `ty` at two places (Bool operand).
    pub(in crate::lower) fn eq_values(&mut self, a: &Place, b: &Place, ty: TyId) -> Operand {
        if self.same_mode && self.cx.is_object(ty) {
            return self.same_values(a, b, ty);
        }
        if let Some(e) = self.nullable_bigint(ty) {
            return self.nullable_bigint_same(a, b, ty, e);
        }
        let vt = self.cx.ty(ty);
        match self.cx.kind(ty) {
            TyKind::Str => {
                let (pa, pb) = (self.addr(a.clone()), self.addr(b.clone()));
                self.str_eq(pa, pb)
            }
            TyKind::Unit | TyKind::Never | TyKind::Literal(_) => {
                Operand::Const(Const::Bool(true), Ty::Bool)
            }
            // `any` / `unknown` (generic code over them): by value, as `===` (keys: SameValueZero).
            TyKind::Dyn(..) if self.cx.is_dynamic(ty) => self.any_same_places(a, b, self.any_cmp()),
            TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..) => {
                self.ref_identity(a, b, ty)
            }
            TyKind::Promise(..) => self.promise_identity(a, b),
            // An `f16`/`bf16` compares by value, never by its bits (#2049): widened to `f32`,
            // then as an `f32` (`-0` is `0`; NaN is itself only as a key or in value mode).
            // Inside a `struct` (#641): the bits.
            _ if self.bits_mode && (vt.is_float() || self.half_of(ty).is_some()) => {
                let (x, y) = (Operand::Copy(a.clone()), Operand::Copy(b.clone()));
                if vt.is_float() {
                    let (x, y) = (self.float_bits(x, vt), self.float_bits(y, vt));
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
                } else {
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
                }
            }
            TyKind::Float(f) if f.is_storage() => {
                let x = self.widen_half(Operand::Copy(a.clone()), f);
                let y = self.widen_half(Operand::Copy(b.clone()), f);
                if self.key_mode {
                    self.same_value_zero(x, y)
                } else if self.value_mode {
                    self.same_value(x, y, Ty::F32)
                } else {
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
                }
            }
            _ if self.key_mode && vt.is_float() => {
                let (x, y) = (Operand::Copy(a.clone()), Operand::Copy(b.clone()));
                self.same_value_zero(x, y)
            }
            _ if self.value_mode && vt.is_float() => {
                let (x, y) = (Operand::Copy(a.clone()), Operand::Copy(b.clone()));
                self.same_value(x, y, vt)
            }
            TyKind::Simd(_) => {
                let (x, y) = (Operand::Copy(a.clone()), Operand::Copy(b.clone()));
                self.simd_same_bits(x, y)
            }
            _ if vt.is_scalar() && !self.boxed_content(ty) => {
                let (x, y) = (Operand::Copy(a.clone()), Operand::Copy(b.clone()));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
            }
            _ => {
                let (pa, pb) = (self.addr(a.clone()), self.addr(b.clone()));
                let g = self.eq_glue();
                self.call_glue(g, ty, vec![pa, pb])
            }
        }
    }

    /// Hash of the value of concrete type `ty` at `place` (U64 operand).
    pub(in crate::lower) fn hash_value(&mut self, place: &Place, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        match self.cx.kind(ty) {
            TyKind::Str => {
                let a = self.addr(place.clone());
                self.str_hash(a)
            }
            TyKind::Unit | TyKind::Never | TyKind::Literal(_) => cint(0, Ty::U64),
            TyKind::Dyn(..) if self.cx.is_dynamic(ty) => self.any_hash(place, cint(0, Ty::U64)),
            // Agreeing with `promise_identity`: a counter, so as itself (hash_words.rs).
            TyKind::Promise(..) => self.promise_id(place),
            // A C struct key hashes its content, as `KeyEq` compares it (same.rs); inside a
            // `struct`, by its bits as below.
            _ if self.cx.c_struct(ty) && !self.bits_mode => {
                let a = self.addr(place.clone());
                self.call_glue(Glue::Hash, ty, vec![a])
            }
            // A `struct` value hashes its content, floats by bits, as `BitsEq` compares it.
            _ if self.cx.value_struct(ty) => {
                let a = self.addr(place.clone());
                self.call_glue(Glue::BitsHash, ty, vec![a])
            }
            _ if self.bits_mode && vt.is_float() => {
                let x = self.float_bits(Operand::Copy(place.clone()), vt);
                self.word_hash(x)
            }
            // A bigint by its value, as `KeyEq` compares it (bigint_eq.rs).
            _ if self.is_bigint(ty) => self.bigint_hash(place, ty),
            TyKind::Option(e, _) if self.is_bigint(e) => self.nullable_bigint_hash(place, ty, e),
            _ if self.cx.is_object(ty) && !self.cx.is_fn_or_dyn(ty) => {
                let h = self.identity_hash(place, ty);
                self.nothing_hash(place, ty, h)
            }
            // Agreeing with `ref_identity`: the boxed closure's env.
            TyKind::Dyn(..) if self.cx.is_generic_fn_value(ty) => {
                self.note_fn_compared(ty);
                let env = self.boxed_env(place);
                let env = self.cast_to(env, Ty::Ptr, Ty::U64);
                self.pointer_hash(env)
            }
            TyKind::Dyn(..) => self.iface_hash(place, ty, cint(0, Ty::U64)),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                self.note_fn_compared(ty);
                // Agreeing with `ref_identity`: the copy kept of a frame's closure, and the function
                // a wrapper wraps.
                let place = &self.kept_env(place);
                let place = &self.fn_root_out_of_line(place);
                let code = Operand::Copy(proj(place, Proj::Field(0)));
                let code = self.cast_to(code, Ty::Ptr, Ty::U64);
                let h = self.pointer_hash(code);
                let env = Operand::Copy(proj(place, Proj::Field(1)));
                let env = self.cast_to(env, Ty::Ptr, Ty::U64);
                let env = self.pointer_hash(env);
                self.fx_combine(h, env)
            }
            // By value, as the key equality above: the widened `f32` hashes as a number
            // (`number_key_hash`: the integer it holds, else its bits; hash_words.rs).
            TyKind::Float(f) if f.is_storage() && !self.bits_mode => {
                let w = self.widen_half(Operand::Copy(place.clone()), f);
                self.number_key_hash(w, Ty::F32)
            }
            _ if vt.is_float() => self.number_key_hash(Operand::Copy(place.clone()), vt),
            TyKind::Simd(_) => {
                let [low, high] = self.simd_halves(Operand::Copy(place.clone()));
                let h = self.word_hash(low);
                self.fx_combine(h, high)
            }
            // An integer (or `bool`, a char) as itself: `Map`'s Fibonacci hashing spreads
            // integers best alone (hash_words.rs).
            _ if vt.is_scalar() && !self.boxed_content(ty) => {
                self.cast_to(Operand::Copy(place.clone()), vt, Ty::U64)
            }
            _ => {
                let a = self.addr(place.clone());
                let g = if self.bits_mode {
                    Glue::BitsHash
                } else {
                    Glue::Hash
                };
                if !(vt == Ty::Ptr && self.cx.boxed(ty)) {
                    return self.call_glue(g, ty, vec![a]);
                }
                let held = Operand::Copy(place.clone());
                self.hash_unless_zero(held, cint(0, Ty::U64), |cx| cx.call_glue(g, ty, vec![a]))
            }
        }
    }

    /// The hash of the interface value at `place` (of type `ty`): its identity's, or of a `struct` value
    /// its content's, by a map's `secret` where that is not 0.
    pub(super) fn iface_hash(&mut self, place: &Place, ty: TyId, secret: Operand) -> Operand {
        self.cx.note_identity(ty);
        // Agreeing with `ref_identity`: the object an adapter wraps (adapters.rs).
        let place = self.through_adapters(place, ty);
        let p = Operand::Copy(proj(&place, Proj::Field(0)));
        let x = self.cast_to(p.clone(), Ty::Ptr, Ty::U64);
        let h = self.pointer_hash(x);
        let h = self.dyn_value_hash(&place, ty, (p, secret), h);
        self.nothing_hash(&place, ty, h)
    }

    /// The hash `h` of the interface value at `place` (of type `ty`, `data` its data pointer),
    /// or, holding a `struct` value, its content's hash: agreeing with same.rs
    /// `dyn_values_same`.
    fn dyn_value_hash(
        &mut self,
        place: &Place,
        ty: TyId,
        (data, secret): (Operand, Operand),
        h: Operand,
    ) -> Operand {
        if !self.cx.holds_values(ty) {
            return h;
        }
        let vt = Operand::Copy(proj(place, Proj::Field(1)));
        self.hash_unless_zero(vt.clone(), h.clone(), |cx| {
            let id = cx.vtable_class_id(vt.clone());
            let lo = cint(crate::lower::class_test::VALUE_IDS as i128, Ty::U64);
            let hi = cint((crate::lower::class_test::VALUE_IDS << 1) as i128, Ty::U64);
            let ge = cx.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ge, id.clone(), lo));
            let lt = cx.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, id, hi));
            let is = cx.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, ge, lt));
            let slot = crate::lower::glue::vtable::SLOT_VALUE_HASH;
            cx.hash_if(is, h, |cx| cx.hash_slot_call(vt, slot, data, secret))
        })
    }

    /// `hash()`, or `otherwise` where the pointer `word` of the key is null: the key of a
    /// deleted `Map` entry is all zeros, and std hashes it to find that no slot points at it
    /// (std/lang/map/live.velt `mapLiveNull`).
    pub(in crate::lower) fn hash_unless_zero(
        &mut self,
        word: Operand,
        otherwise: Operand,
        hash: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let there = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, word, cint(0, Ty::Ptr)));
        self.hash_if(there, otherwise, hash)
    }

    /// `hash()` where `test`, else `otherwise`.
    fn hash_if(
        &mut self,
        test: Operand,
        otherwise: Operand,
        hash: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let r = self.temp(Ty::U64);
        self.assign(Place::local(r), Rvalue::Use(otherwise));
        let (then, done) = (self.new_block(), self.new_block());
        self.branch(test, then, done);
        self.switch_to(then);
        let v = hash(self);
        self.assign(Place::local(r), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(r))
    }

    /// Hash of the object of type `ty` at `place` (a class instance, an object type or an array),
    /// agreeing with `same_values`: its identity. A key must keep it while the map moves it, so
    /// an object type or array hashed is counted (its pointer is the object); until lowering
    /// counts it (the next pass), the address of the place stands in.
    fn identity_hash(&mut self, place: &Place, ty: TyId) -> Operand {
        self.cx.inst.compared.insert(ty);
        if self.cx.copied_object(ty) {
            self.cx.note_identity(ty);
            self.cx.note_share(ty);
        }
        let x = match self.cx.ty(ty) {
            Ty::Ptr => Operand::Copy(place.clone()),
            _ => self.addr(place.clone()),
        };
        let x = self.cast_to(x, Ty::Ptr, Ty::U64);
        self.pointer_hash(x)
    }

    /// A pointer-sized value that still compares and hashes by content: a boxed array / object
    /// (or a nullable one), whose pointer is only its representation (semantics stage 2).
    fn boxed_content(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            TyKind::Option(e, _) => self.cx.boxed(e),
            _ => self.cx.boxed(ty),
        }
    }

    /// `(rotl(h, 5) ^ x) * K`.
    pub(in crate::lower) fn fx_combine(&mut self, h: Operand, x: Operand) -> Operand {
        let l = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Shl, h.clone(), cint(5, Ty::U64)),
        );
        let r = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::UShr, h, cint(59, Ty::U64)));
        let rot = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, l, r));
        let mix = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitXor, rot, x));
        self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, mix, cint(FX_K as u64 as i128, Ty::U64)),
        )
    }

    /// Bits of a float as a key (SameValueZero): `0` for `-0` and one pattern for every `NaN`.
    pub(in crate::lower) fn key_float_bits(&mut self, v: Operand, vt: Ty) -> Operand {
        let bits = self.float_bits(v.clone(), vt);
        let zero = Operand::Const(Const::Float(0.0), vt);
        let is_zero = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, v.clone(), zero));
        let mask = self.bool_mask(is_zero);
        let bits = self.select(mask, cint(0, Ty::U64), bits);
        let is_nan = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, v.clone(), v));
        let mask = self.bool_mask(is_nan);
        self.select(mask, cint(0x7ff8_0000_0000_0000, Ty::U64), bits)
    }

    /// All ones for `true`, all zeros for `false` (a `select` mask).
    pub(super) fn bool_mask(&mut self, b: Operand) -> Operand {
        let one = self.cast_to(b, Ty::Bool, Ty::U64);
        let top = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Shl, one, cint(63, Ty::U64)));
        let signed = self.rvalue_temp(Ty::I64, Rvalue::Cast(top, Ty::I64));
        let fill = self.rvalue_temp(
            Ty::I64,
            Rvalue::Binary(BinOp::Shr, signed, cint(63, Ty::I64)),
        );
        self.rvalue_temp(Ty::U64, Rvalue::Cast(fill, Ty::U64))
    }

    /// Raw bits of a float (through memory: VIR casts are numeric conversions).
    pub(in crate::lower) fn float_bits(&mut self, v: Operand, vt: Ty) -> Operand {
        let (fa, ia) = if vt == Ty::F32 {
            (
                self.cx.new_agg("f32 bits".into(), &[Ty::F32]),
                self.cx.new_agg("u32 bits".into(), &[Ty::U32]),
            )
        } else {
            (
                self.cx.new_agg("f64 bits".into(), &[Ty::F64]),
                self.cx.new_agg("u64 bits".into(), &[Ty::U64]),
            )
        };
        let t = self.temp(Ty::Agg(fa));
        self.assign(Place::local(t), Rvalue::Aggregate(fa, vec![v]));
        let it = if vt == Ty::F32 { Ty::U32 } else { Ty::U64 };
        let bits = Operand::Copy(proj(
            &proj(&Place::local(t), Proj::Cast(ia)),
            Proj::Field(0),
        ));
        self.cast_to(bits, it, Ty::U64)
    }

    /// Parts compared/hashed structurally: (place in `a`, place in `b`, type) per stored field
    /// (`void` fields are always equal).
    pub(super) fn struct_parts(
        &mut self,
        a: &Place,
        b: &Place,
        ty: TyId,
    ) -> Vec<(Place, Place, TyId)> {
        let mut tys = self.cx.part_types(ty);
        // The keys an object has that its type lacks come last (extra_keys.rs): not compared.
        if self.cx.extras_slot(ty).is_some() {
            tys.pop();
        }
        // An object's key order (the last part, `order_slot`) is no part of its content: Node's
        // deep equality ignores the order of keys.
        if self.cx.order_slot(ty).is_some() {
            tys.pop();
        }
        let mut out = vec![];
        for (i, t) in tys.into_iter().enumerate() {
            if !self.cx.is_unit(t) {
                let (x, y) = (
                    self.field_place(a, ty, i as u32),
                    self.field_place(b, ty, i as u32),
                );
                out.push((x, y, t));
            }
        }
        out
    }

    pub(in crate::lower) fn eq_body(&mut self, pa: vir::Local, pb: vir::Local, ty: TyId) {
        if self.guarded(ty) {
            return self.guarded_eq_body(pa, pb, ty);
        }
        let a = self.deref_param(pa, ty);
        let b = self.deref_param(pb, ty);
        let no = self.new_block();
        match self.cx.kind(ty) {
            TyKind::Adt(..) | TyKind::Tuple(_) if !self.is_enum(ty) => {
                for (x, y, t) in self.struct_parts(&a, &b, ty) {
                    let e = self.eq_values(&x, &y, t);
                    self.when(e, no);
                }
            }
            TyKind::Adt(..) => {
                if let Some(e) = self.all_objects_eq(&a, &b, ty) {
                    self.terminate(Terminator::Return(e));
                    self.switch_to(no);
                    let no = Operand::Const(Const::Bool(false), Ty::Bool);
                    self.terminate(Terminator::Return(no));
                    return;
                }
                let (ta, tb) = (
                    Operand::Copy(proj(&a, Proj::Field(0))),
                    Operand::Copy(proj(&b, Proj::Field(0))),
                );
                let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, ta, tb));
                // Different members of `f64 | u8` can still hold equal numbers (eq_numbers.rs).
                let numbers = self.several_numbers(ty);
                // So can those of `Animal | Dog` hold one object (eq_objects.rs).
                let objects = !self.shared_object_members(ty).is_empty();
                // And those of `Kind | "text"` equal strings (eq_strings.rs).
                let strings = self.several_strings(ty);
                let several = numbers || objects || strings;
                let other = match several {
                    true => self.new_block(),
                    false => no,
                };
                self.when(same, other);
                let bb = b.clone();
                self.for_each_variant(&a, ty, |lw, v, parts| {
                    let view = lw.cx.view(ty, v);
                    let bv = proj(&bb, Proj::Cast(view));
                    for (k, (x, t)) in parts.into_iter().enumerate() {
                        let y = proj(&bv, Proj::Field(1 + k as u32));
                        let e = lw.eq_values(&x, &y, t);
                        lw.when(e, no);
                    }
                });
                if several {
                    let done = self.new_block();
                    self.goto(done);
                    self.switch_to(other);
                    let mut found: Option<Operand> = None;
                    for (holds, eq) in [
                        (
                            numbers,
                            Self::numbers_eq as fn(&mut Self, &Place, &Place, TyId) -> _,
                        ),
                        (objects, Self::objects_eq),
                        (strings, Self::strings_eq),
                    ] {
                        if !holds {
                            continue;
                        }
                        let e = eq(self, &a, &b, ty);
                        found = Some(match found {
                            Some(f) => {
                                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, f, e))
                            }
                            None => e,
                        });
                    }
                    let e = found.unwrap_or(Operand::Const(Const::Bool(false), Ty::Bool));
                    self.when(e, no);
                    self.goto(done);
                    self.switch_to(done);
                }
            }
            TyKind::Option(e, _) => self.eq_option(&a, &b, ty, e, no),
            TyKind::Array(e) => {
                let (ca, cb) = (self.content(&a, ty), self.content(&b, ty));
                self.eq_array(&ca, &cb, e, no)
            }
            TyKind::Shared(e) => {
                let bx = self.cx.shared_box(e);
                let inner = |p: &Place| proj(&proj(p, Proj::Deref(Ty::Agg(bx))), Proj::Field(1));
                let r = self.eq_values(&inner(&a), &inner(&b), e);
                self.when(r, no);
            }
            // A literal type or `void` in `any` (the `same` slot of its table, any.rs): one value.
            TyKind::Unit | TyKind::Literal(_) => {}
            // A promise in `any` (the `same` slot of its table): the promise it holds.
            TyKind::Promise(..) => {
                let e = self.promise_identity(&a, &b);
                self.when(e, no);
            }
            // A vector in `any`: by its bits, as a vector field compares (`eq_values`).
            TyKind::Simd(_) => {
                let e = self.simd_same_bits(Operand::Copy(a.clone()), Operand::Copy(b.clone()));
                self.when(e, no);
            }
            // No value has type `never` (the payload of `null`'s type, `T & object` at
            // `T = null`): the glue is never called with one.
            TyKind::Never => {}
            k => crate::lower::ice(format_args!("no equality glue for {k:?}")),
        }
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(true),
            Ty::Bool,
        )));
        self.switch_to(no);
        self.terminate(Terminator::Return(Operand::Const(
            Const::Bool(false),
            Ty::Bool,
        )));
    }

    fn eq_option(&mut self, a: &Place, b: &Place, ty: TyId, e: TyId, no: vir::BlockId) {
        let sa = self.option_is_some(a, ty);
        let sb = self.option_is_some(b, ty);
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, sa.clone(), sb));
        self.when(same, no);
        let yes = self.new_block();
        self.when(sa, yes);
        let (pa, pb) = (self.some_payload(a, ty), self.some_payload(b, ty));
        let r = self.eq_values(&pa, &pb, e);
        self.when(r, no);
        self.goto(yes);
        self.switch_to(yes);
    }

    pub(super) fn eq_array(&mut self, a: &Place, b: &Place, e: TyId, no: vir::BlockId) {
        let la = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(proj(a, Proj::Field(1)))));
        let lb = Operand::Copy(proj(b, Proj::Field(1)));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, la.clone(), lb));
        self.when(same, no);
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, la, |lw, k| {
            let x = lw.elem_place(a, k.clone(), e);
            let y = lw.elem_place(b, k, e);
            let r = lw.eq_values(&x, &y, e);
            lw.when(r, no);
        });
    }

    pub(in crate::lower) fn hash_body(&mut self, p: vir::Local, ty: TyId) {
        let place = self.deref_param(p, ty);
        let h = self.temp(Ty::U64);
        self.assign(Place::local(h), Rvalue::Use(cint(0, Ty::U64)));
        let hv = Operand::Copy(Place::local(h));
        let add = |lw: &mut Self, x: Operand| {
            let n = lw.fx_combine(hv.clone(), x);
            lw.assign(Place::local(h), Rvalue::Use(n));
        };
        match self.cx.kind(ty) {
            TyKind::Tuple(_) | TyKind::Adt(..) if !self.is_enum(ty) => {
                for (x, _, t) in self.struct_parts(&place, &place, ty) {
                    let v = self.hash_value(&x, t);
                    add(self, v);
                }
            }
            TyKind::Adt(..)
                if self.several_numbers(ty)
                    || self.several_strings(ty)
                    || !self.shared_object_members(ty).is_empty() =>
            {
                let strings = self.several_strings(ty);
                let numbers = self.several_numbers(ty);
                let objects = self.shared_object_members(ty);
                self.for_each_variant(&place, ty, |lw, v, parts| {
                    if numbers {
                        if let Some(n) = lw.number_hash(ty, v, &parts) {
                            return add(lw, n);
                        }
                    }
                    if strings {
                        if let Some(n) = lw.string_hash(ty, v, &parts) {
                            return add(lw, n);
                        }
                    }
                    // A member that may hold another's object hashes without its tag.
                    if objects.get(v as usize) != Some(&true) {
                        add(lw, cint(v as i128, Ty::U64));
                    }
                    for (x, t) in parts {
                        let v = lw.hash_value(&x, t);
                        add(lw, v);
                    }
                });
            }
            TyKind::Adt(..) => {
                let tag = Operand::Copy(proj(&place, Proj::Field(0)));
                let t64 = self.cast_to(tag, Ty::U32, Ty::U64);
                add(self, t64);
                self.for_each_variant(&place, ty, |lw, _, parts| {
                    for (x, t) in parts {
                        let v = lw.hash_value(&x, t);
                        add(lw, v);
                    }
                });
            }
            TyKind::Option(e, _) => {
                let some = self.option_is_some(&place, ty);
                let s64 = self.cast_to(some.clone(), Ty::Bool, Ty::U64);
                add(self, s64);
                let done = self.new_block();
                self.when(some, done);
                let payload = self.some_payload(&place, ty);
                let v = self.hash_value(&payload, e);
                add(self, v);
                self.goto(done);
                self.switch_to(done);
            }
            k => crate::lower::ice(format_args!("no hash glue for {k:?}")),
        }
        self.terminate(Terminator::Return(hv_final(h)));
    }
}

fn hv_final(h: vir::Local) -> Operand {
    Operand::Copy(Place::local(h))
}
