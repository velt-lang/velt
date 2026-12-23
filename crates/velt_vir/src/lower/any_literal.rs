//! Values of literal types (`"on" | "off"`, `1 | 2`, `true`) in an `any`: held as the string,
//! number or boolean the type names, which has no storage as a value of the type itself.

use velt_sema::hir::{LitValue, TyId};

use super::any::{TAG_BOOLEAN, TAG_NUMBER, TAG_STRING};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

impl FnLower<'_, '_> {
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
}
