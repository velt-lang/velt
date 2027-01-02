//! Where a `Map` with a secret of its own places a key (std/lang/map/spread.velt).
//!
//! A key made of parts is hashed anew, each part mixed in with the secret: a string's words, a bigint's
//! limbs, a vector's halves, the fields of a tuple or a `struct` value. A number, a `bool` and an object
//! are their hash, which no two of them share, and are placed by it times the secret (which is odd).
//!
//! What an `any` or an interface value holds is asked through its table, whose function takes the secret
//! (`Glue::AnyHash`, `Glue::DataBitsHash`).

use velt_sema::hir::{TyId, TyKind};

use super::Glue;
use crate::lower::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Has a key of type `ty` a hash of its own by a map's secret (module docs)?
    pub(in crate::lower) fn own_hash_by_secret(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            TyKind::Str | TyKind::Simd(_) => true,
            TyKind::Option(e, _) => self.own_hash_by_secret(e),
            TyKind::Dyn(..) => self.cx.is_dynamic(ty) || self.cx.holds_values(ty),
            _ if self.is_bigint(ty) || self.hashed_by_parts(ty) => true,
            TyKind::Adt(..) if self.is_enum(ty) => {
                self.may_be_string(ty) || self.variants_by_secret(ty).contains(&true)
            }
            _ => false,
        }
    }

    /// Is `ty` a tuple or a `struct` value, whose hash is made of its fields'?
    fn hashed_by_parts(&mut self, ty: TyId) -> bool {
        matches!(self.cx.kind(ty), TyKind::Tuple(_))
            || (self.cx.value_struct(ty) || self.cx.c_struct(ty)) && !self.is_enum(ty)
    }

    /// For each member of union `ty`: is it one value with a hash of its own by the secret?
    fn variants_by_secret(&mut self, ty: TyId) -> Vec<bool> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return vec![];
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let of = |lw: &mut Self, v| match lw.cx.variant_tys(ty, v)[..] {
            [t] => lw.own_hash_by_secret(t),
            _ => false,
        };
        (0..n).map(|v| of(self, v)).collect()
    }

    /// Where a map with the secret `secret` (a `U64`) places the key of type `ty` at `place`, agreeing
    /// with `KeyEq`: by its hash made with the secret, or by its hash times the secret.
    pub(in crate::lower) fn hash_by_secret(
        &mut self,
        place: &Place,
        ty: TyId,
        secret: Operand,
    ) -> Operand {
        if matches!(self.cx.kind(ty), TyKind::Str) {
            let a = self.addr(place.clone());
            return self.str_hash_by_secret(a, secret);
        }
        if matches!(self.cx.kind(ty), TyKind::Simd(_)) {
            let [low, high] = self.simd_halves(Operand::Copy(place.clone()));
            let h = self.key_part_by_secret(secret.clone(), low, secret.clone());
            return self.key_part_by_secret(h, high, secret);
        }
        if self.is_bigint(ty) {
            return self.bigint_hash_by(place, ty, secret);
        }
        if self.hashed_by_parts(ty) {
            return self.parts_hash_by_secret(place, ty, secret);
        }
        if !self.own_hash_by_secret(ty) {
            let h = self.hash_value(place, ty);
            return self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, h, secret));
        }
        let out = Place::local(self.temp(Ty::U64));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U64)));
        let other = |lw: &mut Self| {
            let h = lw.hash_value(place, ty);
            let p = Rvalue::Binary(BinOp::Mul, h, secret.clone());
            lw.assign(out.clone(), p);
        };
        match self.cx.kind(ty) {
            TyKind::Option(e, _) => {
                let some = self.option_is_some(place, ty);
                let done = self.new_block();
                self.when(some, done);
                let payload = self.some_payload(place, ty);
                let h = self.hash_by_secret(&payload, e, secret.clone());
                self.assign(out.clone(), Rvalue::Use(h));
                self.goto(done);
                self.switch_to(done);
            }
            // One with a hash of its own by the secret keeps another such times the secret, which is odd.
            TyKind::Dyn(..) => {
                let h = match self.cx.is_dynamic(ty) {
                    true => self.any_hash(place, secret.clone()),
                    false => self.iface_hash(place, ty, secret.clone()),
                };
                self.assign(out.clone(), Rvalue::Binary(BinOp::Mul, h, secret));
            }
            // A union. All of its members that are strings by their text: equal ones are one key.
            _ => {
                let own = self.variants_by_secret(ty);
                self.for_each_variant(place, ty, |lw, v, parts| {
                    let h = match (lw.text_value(ty, v, &parts), &parts[..]) {
                        (Some(text), _) => lw.str_hash_by_secret(text, secret.clone()),
                        (None, [(x, t)]) if own[v as usize] => {
                            lw.hash_by_secret(x, *t, secret.clone())
                        }
                        _ => return other(lw),
                    };
                    lw.assign(out.clone(), Rvalue::Use(h));
                })
            }
        }
        Operand::Copy(out)
    }

    /// `hash_by_secret` of a tuple or a `struct` value.
    fn parts_hash_by_secret(&mut self, place: &Place, ty: TyId, secret: Operand) -> Operand {
        let bits = self.bits_mode || self.cx.value_struct(ty) && !self.cx.c_struct(ty);
        let g = match bits {
            true => Glue::BitsHashBySecret,
            false => Glue::HashBySecret,
        };
        let a = self.addr(place.clone());
        if !(self.cx.ty(ty) == Ty::Ptr && self.cx.boxed(ty)) {
            return self.call_glue(g, ty, vec![a, secret]);
        }
        let held = Operand::Copy(place.clone());
        self.hash_unless_zero(held, cint(0, Ty::U64), |cx| {
            cx.call_glue(g, ty, vec![a, secret])
        })
    }

    /// `Glue::HashBySecret`, and with `bits` `Glue::BitsHashBySecret`.
    pub(super) fn hash_by_secret_body(
        &mut self,
        p: vir::Local,
        secret: Operand,
        ty: TyId,
        bits: bool,
    ) {
        self.bits_mode = bits;
        let place = self.deref_param(p, ty);
        let h = self.temp(Ty::U64);
        self.assign(Place::local(h), Rvalue::Use(secret.clone()));
        for (x, _, t) in self.struct_parts(&place, &place, ty) {
            // What is its hash needs no multiplication of its own: the next one mixes it in.
            let part = match self.own_hash_by_secret(t) {
                true => self.hash_by_secret(&x, t, secret.clone()),
                false => self.hash_value(&x, t),
            };
            let h_now = Operand::Copy(Place::local(h));
            let n = self.key_part_by_secret(h_now, part, secret.clone());
            self.assign(Place::local(h), Rvalue::Use(n));
        }
        self.terminate(Terminator::Return(Operand::Copy(Place::local(h))));
    }
}
