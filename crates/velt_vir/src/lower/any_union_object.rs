//! Which object member of a union an `any` holding an object of another type becomes: the first
//! one the object fits, `{ b: "x", z: 1 }` the second of `{ a: string } | { b: string }` and
//! `{ n: 2.5, z: 1 }` that of `{ n: i32 } | { n: number }`. An object fits when each member the type
//! requires takes what the object has there (any_fits.rs), an integer type only a number it holds
//! (#5849), and an array by its first element. Fits none: the first is made, whose conversion says
//! what is wrong.
//!
//! Only a union with more than one such member asks. The object's members are read for it, and once
//! more by the conversion, so a getter runs again.

use velt_sema::hir::{TyId, TyKind};

use super::any::{TAG_OBJECT, TAG_UNDEFINED};
use super::any_fits::Fits;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

/// How deep objects in objects are looked into; past it an object's own conversion tells.
const DEPTH: u32 = 3;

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
        let other = self.new_block();
        // No route for a trap's error out of the conversion, as in the fill (any_object_fill.rs).
        let routes = std::mem::replace(&mut self.proxy_routes, false);
        let keeps = std::mem::take(&mut self.keeps_members);
        let tag = self.any_tag_of(Operand::Copy(proj(p, Proj::Field(1))));
        let object = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_OBJECT as i128, Ty::U64));
        let object = self.rvalue_temp(Ty::Bool, object);
        let (look, none) = (self.new_block(), self.new_block());
        self.branch(object, look, none);
        self.switch_to(look);
        for &(v, pt) in members {
            let no = self.new_block();
            self.object_fits(p, pt, DEPTH, no);
            self.proxy_routes = routes;
            self.keeps_members = keeps;
            make(self, v, pt);
            self.goto(other);
            self.proxy_routes = false;
            self.keeps_members = false;
            self.switch_to(no);
        }
        self.goto(none);
        self.proxy_routes = routes;
        self.keeps_members = keeps;
        self.switch_to(none);
        make(self, first, first_ty);
        self.goto(other);
        self.switch_to(other);
    }

    /// Whether an object of another type becomes a `t` by its fields: it is filled from them, or in
    /// a program with proxies viewed as one.
    fn object_by_fields(&mut self, t: TyId) -> bool {
        let object = matches!(self.cx.kind(t), TyKind::Adt(..)) && !self.cx.is_class(t);
        self.object_fills(t, false)
            || (object && self.prelude_record(t).is_none() && self.cx.proxiable(t))
    }

    /// Goes on in the current block when the object the `any` at `p` holds has what the object type
    /// `t` requires (module docs), to `no` when not. The `any` is only read.
    fn object_fits(&mut self, p: &Place, t: TyId, depth: u32, no: BlockId) {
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
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let part = |i| Operand::Copy(proj(p, Proj::Field(i)));
        let tys = self.cx.adt_field_tys(t);
        for (i, ((name, optional), fty)) in fields.into_iter().zip(tys).enumerate() {
            if name.starts_with('#') {
                continue;
            }
            let fty = match self.cx.cell_field(t, i as u32) {
                Some((_, value)) => value,
                None => fty,
            };
            let at = Place::local(self.temp(avt));
            let ta = self.addr(at.clone());
            let key = self.str_lit(&name);
            let key = self.operand_addr(key, Ty::Agg(crate::vir::STR_AGG));
            self.any_get_str(&part(0), &part(1), key, ta);
            let (yes, misfit, next) = (self.new_block(), self.new_block(), self.new_block());
            let tag = self.any_tag_of(Operand::Copy(proj(&at, Proj::Field(1))));
            if optional {
                let undef = cint(TAG_UNDEFINED as i128, Ty::U64);
                let absent = Rvalue::Binary(BinOp::Eq, tag.clone(), undef);
                let absent = self.rvalue_temp(Ty::Bool, absent);
                let there = self.new_block();
                self.branch(absent, yes, there);
                self.switch_to(there);
            }
            if depth > 0 && self.object_by_fields(fty) {
                let object = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_OBJECT as i128, Ty::U64));
                let object = self.rvalue_temp(Ty::Bool, object);
                let inner = self.new_block();
                self.branch(object, inner, misfit);
                self.switch_to(inner);
                self.object_fits(&at, fty, depth - 1, misfit);
                self.goto(yes);
            } else {
                let first = std::mem::replace(&mut self.first_items, DEPTH + 1);
                self.when_fits(&at, fty, Fits::Inner, yes);
                self.first_items = first;
                self.goto(misfit);
            }
            self.switch_to(misfit);
            self.drop_glue(at.clone(), any);
            self.goto(no);
            self.switch_to(yes);
            self.drop_glue(at, any);
            self.goto(next);
            self.switch_to(next);
        }
    }
}
