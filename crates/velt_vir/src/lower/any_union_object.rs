//! Which object member of a union an `any` holding an object of another type becomes: the first
//! one the object fits, `{ b: "x", z: 1 }` the second of `{ a: string } | { b: string }` and
//! `{ n: 2.5, z: 1 }` that of `{ n: i32 } | { n: number }`. An object fits when each member the type
//! requires takes what the object has there (any_fits.rs), an integer type only a number it holds
//! (#5849), and an array by its first element. A type that requires more is asked first, so
//! `{ a: "1", b: 2, z: 1 }` is the second of `{ a: string } | { a: string; b: number }`. Fits none:
//! the first of the union is made, whose conversion says what is wrong.
//!
//! The question converts nothing: an object built for it would stay in the memo of the conversion
//! it is part of (any_memo.velt) after it was freed. So objects and tuples in the object are asked
//! by their own members, each type by a function of its own (`Glue::AnyMembersFit`), which counts
//! how deep it is: an object may hold itself. What is deeper fits, and its conversion tells.
//!
//! Only a union with more than one such member asks. The object's members are read for it, and once
//! more by the conversion, so a getter runs again.

use std::cmp::Reverse;

use velt_sema::hir::{TyId, TyKind};

use super::any::{TAG_ARRAY_BIT, TAG_MASK, TAG_OBJECT, TAG_UNDEFINED};
use super::any_fits::Fits;
use super::glue::Glue;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, BlockId, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// How many objects in objects are looked into.
const DEPTH: i128 = 6;

/// How many arrays in arrays are looked into (`FnLower::first_items`).
const ARRAYS: u32 = 4;

impl FnLower<'_, '_> {
    /// The object at the `any` `p` (only read) made as one of `members` of the union `ty` (their
    /// variants and types): `make` writes the conversion to one, which goes on in the current block
    /// where it isn't made.
    pub(super) fn union_object_member(
        &mut self,
        p: &Place,
        ty: TyId,
        members: &[(u32, TyId)],
        make: impl Fn(&mut Self, u32, TyId),
    ) {
        let Some(&(first, first_ty)) = members.first() else {
            return;
        };
        if members.len() == 1 || self.cx.hir.dyn_members().is_none() || self.cx.mentions_ph(ty) {
            return make(self, first, first_ty);
        }
        let mut order = members.to_vec();
        order.sort_by_key(|&(_, t)| Reverse(self.member_counts(t)));
        let other = self.new_block();
        for (v, pt) in order {
            let fits = self.members_fit(p, pt, cint(DEPTH, Ty::U64));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(fits, yes, no);
            self.switch_to(yes);
            make(self, v, pt);
            self.goto(other);
            self.switch_to(no);
        }
        make(self, first, first_ty);
        self.goto(other);
        self.switch_to(other);
    }

    /// How many members the object type `t` requires, and how many it has.
    fn member_counts(&self, t: TyId) -> (usize, usize) {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return (0, 0);
        };
        let fields = &self.cx.adt_def(d).fields;
        let named = || fields.iter().filter(|f| !f.name.starts_with('#'));
        let required = named().filter(|f| !(f.optional || f.cell)).count();
        (required, named().count())
    }

    /// In the question of an object's members ([`Self::members_fit_body`]): goes to `yes` when the
    /// `any` at `vp` holds an object or a tuple that fits the type `t` by its members, on in the
    /// current block when not. `false`: `t` is no such type, or this is no such question.
    pub(super) fn when_members_fit(&mut self, vp: &Place, t: TyId, yes: BlockId) -> bool {
        let Some(depth) = self.fits_depth else {
            return false;
        };
        if !matches!(self.cx.kind(t), TyKind::Tuple(_)) && !self.object_by_fields(t) {
            return false;
        }
        let fits = self.members_fit(vp, t, Operand::Copy(Place::local(depth)));
        let no = self.new_block();
        self.branch(fits, yes, no);
        self.switch_to(no);
        true
    }

    /// Whether an object of another type becomes a `t` by its fields: it is filled from them, or in
    /// a program with proxies viewed as one.
    fn object_by_fields(&mut self, t: TyId) -> bool {
        let object = matches!(self.cx.kind(t), TyKind::Adt(..)) && !self.cx.is_class(t);
        self.object_fills(t, false)
            || (object && self.prelude_record(t).is_none() && self.cx.proxiable(t))
    }

    /// `Glue::AnyMembersFit` of the object or tuple type `t` for the `any` at `vp`, which is only
    /// read, looking into `depth` objects in objects.
    fn members_fit(&mut self, vp: &Place, t: TyId, depth: Operand) -> Operand {
        let v = self.addr(vp.clone());
        self.call_glue(Glue::AnyMembersFit, t, vec![v, depth])
    }

    /// `Glue::AnyMembersFit` of `t`: does the `any` at `v` hold an object (an array, for a tuple)
    /// that has what `t` requires (module docs)?
    pub(super) fn members_fit_body(&mut self, v: vir::Local, depth: vir::Local, t: TyId) {
        let any = self.cx.any_ty();
        let p = self.deref_param(v, any);
        let answer = |b| Terminator::Return(Operand::Const(Const::Bool(b), Ty::Bool));
        let desc = Operand::Copy(proj(&p, Proj::Field(1)));
        let tuple = match self.cx.kind(t) {
            TyKind::Tuple(es) => Some(es),
            _ => None,
        };
        let is = if tuple.is_some() {
            // Without the bits of the symbol keys (any_symbol_fields.rs).
            let word = self.any_tag_word(desc);
            let bits = cint((TAG_MASK | TAG_ARRAY_BIT) as i128, Ty::U64);
            let word = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, word, bits));
            Rvalue::Binary(
                BinOp::Eq,
                word,
                cint((TAG_OBJECT | TAG_ARRAY_BIT) as i128, Ty::U64),
            )
        } else {
            let tag = self.any_tag_of(desc);
            Rvalue::Binary(BinOp::Eq, tag, cint(TAG_OBJECT as i128, Ty::U64))
        };
        let is = self.rvalue_temp(Ty::Bool, is);
        let (object, no) = (self.new_block(), self.new_block());
        self.branch(is, object, no);
        self.switch_to(no);
        self.terminate(answer(false));
        self.switch_to(object);
        let depth = Operand::Copy(Place::local(depth));
        let end = Rvalue::Binary(BinOp::Eq, depth.clone(), cint(0, Ty::U64));
        let end = self.rvalue_temp(Ty::Bool, end);
        let (deep, look) = (self.new_block(), self.new_block());
        self.branch(end, deep, look);
        self.switch_to(deep);
        self.terminate(answer(true));
        self.switch_to(look);
        let left = self.temp(Ty::U64);
        let less = Rvalue::Binary(BinOp::Sub, depth, cint(1, Ty::U64));
        self.assign(Place::local(left), less);
        self.fits_depth = Some(left);
        self.first_items = ARRAYS;
        match tuple {
            Some(es) => {
                for (i, e) in es.into_iter().enumerate() {
                    self.member_fits(&p, &i.to_string(), (e, false), no);
                }
            }
            None => self.fields_fit(&p, t, no),
        }
        self.terminate(answer(true));
    }

    /// Goes on in the current block when the object the `any` at `p` holds has the fields the
    /// object type `t` requires, to `no` when not.
    fn fields_fit(&mut self, p: &Place, t: TyId, no: BlockId) {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return;
        };
        let fields: Vec<(String, bool)> = (self.cx.adt_def(d).fields.iter())
            .map(|f| (f.name.clone(), f.optional || f.cell))
            .collect();
        // An object with a call signature is a function.
        if fields.first().is_some_and(|(n, _)| n == "#call") {
            self.goto(no);
            let dead = self.new_block();
            return self.switch_to(dead);
        }
        let tys = self.cx.adt_field_tys(t);
        for (i, ((name, optional), fty)) in fields.into_iter().zip(tys).enumerate() {
            if name.starts_with('#') {
                continue;
            }
            let fty = match self.cx.cell_field(t, i as u32) {
                Some((_, value)) => value,
                None => fty,
            };
            self.member_fits(p, &name, (fty, optional), no);
        }
    }

    /// Goes on in the current block when type `t` takes the member `name` of the object the `any`
    /// at `p` holds, or an `optional` one isn't there; to `no` when not.
    fn member_fits(&mut self, p: &Place, name: &str, (t, optional): (TyId, bool), no: BlockId) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let part = |i| Operand::Copy(proj(p, Proj::Field(i)));
        let at = Place::local(self.temp(avt));
        let ta = self.addr(at.clone());
        let key = self.str_lit(name);
        let key = self.operand_addr(key, Ty::Agg(vir::STR_AGG));
        self.any_get_str(&part(0), &part(1), key, ta);
        let yes = self.new_block();
        if optional {
            let tag = self.any_tag_of(Operand::Copy(proj(&at, Proj::Field(1))));
            let absent = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_UNDEFINED as i128, Ty::U64));
            let absent = self.rvalue_temp(Ty::Bool, absent);
            let there = self.new_block();
            self.branch(absent, yes, there);
            self.switch_to(there);
        }
        self.when_fits(&at, t, Fits::Inner, yes);
        self.drop_glue(at.clone(), any);
        self.goto(no);
        self.switch_to(yes);
        self.drop_glue(at, any);
    }
}
