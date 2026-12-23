//! `AnyTo` of an `any` to an enum type without payloads (a C-like or string enum, as a
//! parameter of a function called through `any`): the member whose string or number the `any`
//! holds, as `param_any.rs` `any_enum_into` boxes a member, else a `TypeError` naming the enum.

use velt_sema::hir::{DefId, FloatTy, TyId, TyKind};

use super::any::{TAG_NUMBER, TAG_STRING};
use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// Is `ty` an enum whose members carry no payload (boxed as their string or number)?
    pub(super) fn any_unboxes_enum(&self, ty: TyId) -> Option<DefId> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        if !self.is_enum(ty) || self.cx.is_union(ty) {
            return None;
        }
        let e = self.cx.enum_def(d);
        e.variants.iter().all(|v| v.payload.is_empty()).then_some(d)
    }

    /// Does the `any` at `p` (kept) hold the number or string of a member of the enum `ty`?
    pub(super) fn any_holds_member(&mut self, p: &Place, ty: TyId) -> Operand {
        let members: Vec<(i64, Option<String>)> = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => (self.cx.enum_def(d).variants.iter())
                .map(|m| (m.discriminant, m.str_value.clone()))
                .collect(),
            _ => vec![],
        };
        let out = Place::local(self.temp(Ty::Bool));
        let no = Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        self.assign(out.clone(), no);
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let done = self.new_block();
        let strings = members.iter().any(|(_, s)| s.is_some());
        let numbers = members.iter().any(|(_, s)| s.is_none());
        for (held, tag_of) in [(strings, TAG_STRING), (numbers, TAG_NUMBER)] {
            if !held {
                continue;
            }
            let want = cint(tag_of as i128, Ty::U64);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), want));
            let (test, next) = (self.new_block(), self.new_block());
            self.branch(is, test, next);
            self.switch_to(test);
            let number = (tag_of == TAG_NUMBER).then(|| self.any_key_number(p));
            for (disc, text) in &members {
                let eq = match (text, &number) {
                    (Some(s), None) => {
                        let lit = self.str_lit(s);
                        let lit = self.operand_addr(lit, Ty::Agg(STR_AGG));
                        self.str_eq(Operand::Copy(proj(p, Proj::Field(0))), lit)
                    }
                    (None, Some(n)) => {
                        let value = Operand::Const(Const::Float(*disc as f64), Ty::F64);
                        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, n.clone(), value))
                    }
                    _ => continue,
                };
                let (hit, other) = (self.new_block(), self.new_block());
                self.branch(eq, hit, other);
                self.switch_to(hit);
                let yes = Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool));
                self.assign(out.clone(), yes);
                self.goto(done);
                self.switch_to(other);
            }
            self.goto(done);
            self.switch_to(next);
        }
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The member of enum `d` (type `ty`) the `any` at `p` (of type `from`, owned, consumed
    /// here) holds: a string member's text, or a number equal to a numeric member's value.
    pub(super) fn any_unbox_enum(&mut self, p: &Place, from: TyId, ty: TyId, d: DefId) -> Operand {
        let members: Vec<(i64, Option<String>)> = (self.cx.enum_def(d).variants.iter())
            .map(|m| (m.discriminant, m.str_value.clone()))
            .collect();
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        let zero = self.zero_value(vt);
        self.assign(out.clone(), Rvalue::Use(zero));
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let done = self.new_block();
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let str_ty = self.cx.str_ty();
        let want = self.vtable_addr(VtableKey::Impl(imp, str_ty));
        let is_str = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
        let (text, number) = (self.new_block(), self.new_block());
        self.branch(is_str, text, number);
        // A string: the string member with that text.
        self.switch_to(text);
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        for (disc, s) in members
            .iter()
            .filter_map(|(d, s)| Some((*d, s.as_deref()?)))
        {
            let lit = self.str_lit(s);
            let la = self.operand_addr(lit, Ty::Agg(STR_AGG));
            let eq = self.str_eq(data.clone(), la);
            let (hit, next) = (self.new_block(), self.new_block());
            self.branch(eq, hit, next);
            self.switch_to(hit);
            self.drop_glue(p.clone(), from);
            self.assign(out.clone(), Rvalue::Use(cint(disc as i128, vt)));
            self.goto(done);
            self.switch_to(next);
        }
        self.any_type_error_owning(p, from, ty);
        // Anything else: a number, the numeric member of that value.
        self.switch_to(number);
        let f64_ty = self.cx.intern(TyKind::Float(FloatTy::F64));
        let n = self.any_unbox(p, from, f64_ty);
        for disc in members.iter().filter(|(_, s)| s.is_none()).map(|(d, _)| *d) {
            let value = Operand::Const(Const::Float(disc as f64), Ty::F64);
            let eq = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, n.clone(), value));
            let (hit, next) = (self.new_block(), self.new_block());
            self.branch(eq, hit, next);
            self.switch_to(hit);
            self.assign(out.clone(), Rvalue::Use(cint(disc as i128, vt)));
            self.goto(done);
            self.switch_to(next);
        }
        self.any_type_error(desc, ty);
        self.switch_to(done);
        Operand::Copy(out)
    }
}
