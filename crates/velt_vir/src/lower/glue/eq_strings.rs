//! Equality and hash of a union with a string enum and another member that is a string (`Kind |
//! "text"`, or `T | string` at `T = Kind`; a written `Kind | string` is `string`). An enum's
//! members are strings in TypeScript, so two such values are equal when their strings are,
//! whichever members hold them, and hash alike (as `eq_numbers.rs` has it for numbers).

use velt_sema::hir::{LitValue, TyId, TyKind};

use crate::lower::any::TAG_STRING;
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// A member of a union that is a string.
enum Text {
    /// A `string`.
    Str,
    /// A literal type: its value.
    Literal(String),
    /// A string enum: its members' strings.
    Enum(Vec<String>),
}

impl FnLower<'_, '_> {
    /// Does the union `ty` have a string enum and another member that is a string?
    pub(super) fn several_strings(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let texts: Vec<Text> = (0..n).filter_map(|v| self.text_member(ty, v)).collect();
        texts.len() >= 2 && texts.iter().any(|t| matches!(t, Text::Enum(_)))
    }

    fn text_member(&mut self, ty: TyId, v: u32) -> Option<Text> {
        let [t] = self.cx.variant_tys(ty, v)[..] else {
            return None;
        };
        match self.cx.kind(t) {
            TyKind::Str => Some(Text::Str),
            TyKind::Literal(LitValue::Str(s)) => Some(Text::Literal(s)),
            _ => self.enum_strings(t).map(Text::Enum),
        }
    }

    /// The address of the string member `v` of union `ty` is, from the member's `parts`.
    fn text_value(&mut self, ty: TyId, v: u32, parts: &[(Place, TyId)]) -> Option<Operand> {
        let str_ = Ty::Agg(STR_AGG);
        let text = match self.text_member(ty, v)? {
            Text::Str => return Some(self.addr(parts.first()?.0.clone())),
            Text::Literal(s) => self.str_lit(&s),
            Text::Enum(strings) => {
                let out = Place::local(self.temp(str_));
                let first = self.str_lit("");
                self.assign(out.clone(), Rvalue::Use(first));
                self.for_each_string(&parts.first()?.0, &strings, |lw, s| {
                    let s = lw.str_lit(s);
                    lw.assign(out.clone(), Rvalue::Use(s));
                });
                Operand::Copy(out)
            }
        };
        Some(self.operand_addr(text, str_))
    }

    /// Whether two values of union `ty` that hold different members are equal: both members are
    /// strings, and equal ones (Bool operand).
    pub(super) fn strings_eq(&mut self, a: &Place, b: &Place, ty: TyId) -> Operand {
        let r = Place::local(self.temp(Ty::Bool));
        let no = Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        self.assign(r.clone(), no);
        self.for_each_variant(a, ty, |lw, v, parts| {
            let Some(x) = lw.text_value(ty, v, &parts) else {
                return;
            };
            lw.for_each_variant(b, ty, |lw, w, parts| {
                if w == v {
                    return;
                }
                if let Some(y) = lw.text_value(ty, w, &parts) {
                    let e = lw.str_eq(x.clone(), y);
                    lw.assign(r.clone(), Rvalue::Use(e));
                }
            });
        });
        Operand::Copy(r)
    }

    /// The hash part of member `v` of union `ty` when it is a string.
    pub(super) fn string_hash(
        &mut self,
        ty: TyId,
        v: u32,
        parts: &[(Place, TyId)],
    ) -> Option<Operand> {
        let text = self.text_value(ty, v, parts)?;
        Some(self.str_hash(text))
    }

    /// May a value of type `ty` be a string: is it `string`, nullable or a member of a union too, or
    /// a dynamic type (`any`, `unknown`)?
    pub(in crate::lower) fn may_be_string(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            TyKind::Str => true,
            TyKind::Option(e, _) => self.may_be_string(e),
            TyKind::Dyn(..) => self.cx.is_dynamic(ty),
            TyKind::Adt(d, _) if self.is_enum(ty) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n).any(|v| matches!(self.text_member(ty, v), Some(Text::Str)))
            }
            _ => false,
        }
    }

    /// Where a map with the secret `secret` (a `U64`) places the key of type `ty` at `place`
    /// (std/lang/map/spread.velt): a string, whatever type holds it, by the hash made with the
    /// secret, as strings with one hash can be chosen; any other key by its hash times the secret,
    /// which is odd, and where `ty` may be a string, by that product parted ([`Self::parted`]). (The
    /// lookups of a map without such keys have the product alone, `hash(k) * secret`, and its secret
    /// is one that spreads its keys: std's `secretFor`.)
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
        if !self.may_be_string(ty) {
            let h = self.hash_value(place, ty);
            return self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, h, secret));
        }
        let out = Place::local(self.temp(Ty::U64));
        self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U64)));
        let other = |lw: &mut Self| {
            let h = lw.hash_value(place, ty);
            let p = Rvalue::Binary(BinOp::Mul, h, secret.clone());
            let p = lw.rvalue_temp(Ty::U64, p);
            let p = lw.parted(p);
            lw.assign(out.clone(), Rvalue::Use(p));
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
            TyKind::Dyn(..) => {
                let tag = self.any_tag_of(Operand::Copy(proj(place, Proj::Field(1))));
                let string = cint(TAG_STRING as i128, Ty::U64);
                let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, string));
                let (text, rest, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(is, text, rest);
                self.switch_to(text);
                let data = Operand::Copy(proj(place, Proj::Field(0)));
                let h = self.str_hash_by_secret(data, secret.clone());
                self.assign(out.clone(), Rvalue::Use(h));
                self.goto(done);
                self.switch_to(rest);
                other(self);
                self.goto(done);
                self.switch_to(done);
            }
            // A union. All of its members that are strings by their text: equal ones are one key.
            _ => self.for_each_variant(place, ty, |lw, v, parts| {
                match lw.text_value(ty, v, &parts) {
                    Some(text) => {
                        let h = lw.str_hash_by_secret(text, secret.clone());
                        lw.assign(out.clone(), Rvalue::Use(h));
                    }
                    None => other(lw),
                }
            }),
        }
        Operand::Copy(out)
    }

    /// `p`, a hash times a secret, in two rounds of a shift and a multiplication: by some secrets the
    /// products of keys a step apart (numbers in a row) lie in heaps. One round leaves those whose step
    /// is a multiple of 2^32. No two products get one value.
    fn parted(&mut self, p: Operand) -> Operand {
        const K: u64 = 0x9e37_79b9_7f4a_7c15;
        [32, 29].into_iter().fold(p, |p, by| {
            let high = Rvalue::Binary(BinOp::Shr, p.clone(), cint(by, Ty::U64));
            let high = self.rvalue_temp(Ty::U64, high);
            let mixed = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitXor, p, high));
            let k = cint(i128::from(K), Ty::U64);
            self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, mixed, k))
        })
    }
}
