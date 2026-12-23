//! Values of literal types (`"on" | "off"`, `1 | 2`, `true`) in an `any`: held as the string,
//! number or boolean the type names, which has no storage as a value of the type itself.

use velt_sema::hir::{LitValue, TyId, TyKind};

use super::any::{TAG_BOOLEAN, TAG_NUMBER, TAG_STRING};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// [`Self::any_holds_literal`] for the member `l` of a union (`1 | 2`): no for a number in a
    /// member of an object that is copied (`FnLower::copied_members`).
    pub(super) fn any_holds_literal_member(&mut self, p: &Place, l: &LitValue) -> Operand {
        let number = matches!(l, LitValue::Int(..) | LitValue::Float(..));
        match number && self.copied_members {
            true => Operand::Const(Const::Bool(false), Ty::Bool),
            false => self.any_holds_literal(p, l),
        }
    }

    /// Does the `any` at `p` (kept) hold the value `l`?
    pub(super) fn any_holds_literal(&mut self, p: &Place, l: &LitValue) -> Operand {
        let want = match l {
            LitValue::Str(_) => TAG_STRING,
            LitValue::Bool(_) => TAG_BOOLEAN,
            LitValue::Int(..) | LitValue::Float(..) => TAG_NUMBER,
        };
        let out = Place::local(self.temp(Ty::Bool));
        let no = Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        self.assign(out.clone(), no);
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let want = cint(want as i128, Ty::U64);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want));
        let (test, done) = (self.new_block(), self.new_block());
        self.branch(is, test, done);
        self.switch_to(test);
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let number = |lw: &mut Self, value: f64| {
            let held = lw.any_key_number(p);
            let value = Operand::Const(Const::Float(value), Ty::F64);
            lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, held, value))
        };
        let eq = match l {
            LitValue::Str(s) => {
                let lit = self.str_lit(s);
                let lit = self.operand_addr(lit, Ty::Agg(STR_AGG));
                self.str_eq(data, lit)
            }
            LitValue::Bool(b) => {
                let at = self.operand_place(data, Ty::Ptr);
                let held = Operand::Copy(proj(&at, Proj::Deref(Ty::Bool)));
                let b = Operand::Const(Const::Bool(*b), Ty::Bool);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, held, b))
            }
            LitValue::Int(_, n) => number(self, *n as f64),
            LitValue::Float(_, bits) => number(self, f64::from_bits(*bits)),
        };
        self.assign(out.clone(), Rvalue::Use(eq));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The `any` at `p` (of type `from`, owned, consumed here) as the literal type `ty` of the
    /// value `l`: nothing, or a `TypeError` where it holds another value.
    pub(super) fn any_unbox_literal(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        l: &LitValue,
    ) -> Operand {
        let ok = self.any_holds_literal(p, l);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(ok, yes, no);
        self.switch_to(no);
        self.any_type_error_owning(p, from, ty);
        self.switch_to(yes);
        self.drop_glue(p.clone(), from);
        super::unit()
    }
    /// Does each member of the object the `any` at `p` (kept) holds, one of a type of `sources`,
    /// fit the object type `ty` where that is of literals and the object's is not
    /// (`{ mode: string }` seen as a `{ mode: "on" | "off" }`)? `None` where there is no such
    /// member. Asked before a view is made: a value that doesn't fit is the conversion's
    /// `TypeError`, where a `catch` around it takes it, not that of a later read.
    pub(super) fn literal_members_fit(
        &mut self,
        p: &Place,
        sources: &[TyId],
        ty: TyId,
    ) -> Option<Operand> {
        if !self.checks_literals(sources, ty, &mut vec![]) {
            return None;
        }
        let fits = Place::local(self.temp(Ty::Bool));
        self.assign(fits.clone(), Rvalue::Use(Self::ctrue()));
        self.and_literal_members(p, sources, ty, &fits, &mut vec![]);
        Some(Operand::Copy(fits))
    }

    /// `fits` made false where a member of the object the `any` at `p` holds doesn't fit
    /// ([`Self::literal_members_fit`]). `seen`: the types on the way, each checked once.
    fn and_literal_members(
        &mut self,
        p: &Place,
        sources: &[TyId],
        ty: TyId,
        fits: &Place,
        seen: &mut Vec<TyId>,
    ) {
        seen.push(ty);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        for (name, from, to) in self.shared_members(sources, ty) {
            let core = self.option_core(to);
            let literal = self.only_literals(core) && !from.iter().all(|&f| self.only_literals(f));
            let inner = !literal && self.checks_literals(&from, core, &mut seen.clone());
            if !literal && !inner {
                continue;
            }
            let tmp = Place::local(self.temp(avt));
            let ta = self.addr(tmp.clone());
            let key = self.str_lit(&name);
            let ka = self.operand_addr(key, Ty::Agg(STR_AGG));
            let data = Operand::Copy(proj(p, Proj::Field(0)));
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            self.any_get_str(&data, &desc, ka, ta);
            if literal {
                let ok = self.value_accepts(&tmp, to);
                let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(fits.clone()), ok);
                self.assign(fits.clone(), both);
            } else {
                // An absent or `null` one has no members.
                let tag = self.any_tag_of(Operand::Copy(proj(&tmp, Proj::Field(1))));
                let want = cint(super::any::TAG_OBJECT as i128, Ty::U64);
                let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, want));
                let (object, done) = (self.new_block(), self.new_block());
                self.branch(is, object, done);
                self.switch_to(object);
                self.and_literal_members(&tmp, &from, core, fits, seen);
                self.goto(done);
                self.switch_to(done);
            }
            self.drop_glue(tmp, any);
        }
        seen.pop();
    }

    /// Has `ty`, or an object type it holds, a member [`Self::literal_members_fit`] checks?
    fn checks_literals(&mut self, sources: &[TyId], ty: TyId, seen: &mut Vec<TyId>) -> bool {
        if seen.contains(&ty) {
            return false;
        }
        seen.push(ty);
        let found = (self.shared_members(sources, ty))
            .into_iter()
            .any(|(_, from, to)| {
                let core = self.option_core(to);
                match self.only_literals(core) {
                    true => !from.iter().all(|&f| self.only_literals(f)),
                    false => self.checks_literals(&from, core, seen),
                }
            });
        seen.pop();
        found
    }

    /// The fields of object type `ty` that types of `sources` have too: the name, the types of
    /// theirs (out of their options) and its own.
    fn shared_members(&mut self, sources: &[TyId], ty: TyId) -> Vec<(String, Vec<TyId>, TyId)> {
        let Some((d, _)) = self.plain_adt(ty) else {
            return vec![];
        };
        let names: Vec<String> = (self.cx.adt_def(d).fields.iter())
            .map(|f| f.name.clone())
            .collect();
        let tys = self.cx.adt_field_tys(ty);
        let mut out = vec![];
        for (name, to) in names.into_iter().zip(tys) {
            let mut from = vec![];
            for &s in sources {
                if self.plain_adt(s).is_none() {
                    continue;
                }
                if let Some(i) = self.field_named(s, &name) {
                    let t = self.cx.member_ty(s, i);
                    from.push(self.option_core(t));
                }
            }
            if !from.is_empty() {
                out.push((name, from, to));
            }
        }
        out
    }

    /// `t` out of its option.
    fn option_core(&self, t: TyId) -> TyId {
        match self.cx.kind(t) {
            TyKind::Option(inner, _) => inner,
            _ => t,
        }
    }

    /// Is `t` a literal type or a union of them?
    fn only_literals(&mut self, t: TyId) -> bool {
        match self.cx.is_union(t) {
            true => (self.union_members(t).into_iter()).all(|m| self.only_literals(m)),
            false => matches!(self.cx.kind(t), TyKind::Literal(_)),
        }
    }
}
