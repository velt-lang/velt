//! The report of an uncaught `ThrownValue` (std/lang/hooks/thrown.velt): what was thrown, as Node
//! prints it (`throw "text"` reports `text`), not the error that carried it.

use super::any::{SLOT_NUMBER, TAG_NUMBER};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};
use velt_sema::hir::{self, DefId, TyId, TyKind};

/// The class's name, and the name its module notes where a program can make one.
const CLASS: &str = "std/lang/hooks/thrown::ThrownValue";
const USED: &str = "thrownValue";

impl FnLower<'_, '_> {
    /// Appends to the builder at `buf` the report of the error at `ep` of the class `err`: the thrown
    /// value where `err` is `Error` itself and the object is a `ThrownValue`, else Node's header.
    pub(super) fn push_error_or_thrown(&mut self, buf: &Operand, ep: &Place, err: TyId) {
        let Some((class, index, value)) = self.thrown_value_class(err) else {
            return self.push_error_header(buf, ep, err);
        };
        let holds = self.instance_test(ep, err, class);
        let (value_bb, error_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(holds, value_bb, error_bb);
        self.switch_to(value_bb);
        let ty = self.cx.intern(TyKind::Adt(class, vec![]));
        let place = self.field_place(ep, ty, index);
        self.push_thrown_any(buf, &place, value, done);
        self.switch_to(error_bb);
        self.push_error_header(buf, ep, err);
        self.goto(done);
        self.switch_to(done);
    }

    /// Appends the thrown value at `place`, of the dynamic type `ty`, then on to `done`: a number as
    /// `String(x)` writes it (Node prints `0` for `throw -0`).
    fn push_thrown_any(&mut self, buf: &Operand, place: &Place, ty: TyId, done: BlockId) {
        let desc = Operand::Copy(proj(place, Proj::Field(1)));
        let tag = self.any_tag_of(desc.clone());
        let number = cint(TAG_NUMBER as i128, Ty::U64);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, number));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let data = Operand::Copy(proj(place, Proj::Field(0)));
        let x = self.any_slot_call(desc, SLOT_NUMBER, vec![data], Ty::F64);
        let at = self.operand_place(x, Ty::F64);
        let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
        self.format_top(buf, &at, f64_);
        self.goto(done);
        self.switch_to(no);
        self.push_thrown_value(buf, place, ty);
        self.goto(done);
    }

    /// Is `[INSPECT]()` method `m` that of `ThrownValue`?
    pub(super) fn is_thrown_value(&self, m: DefId) -> bool {
        let owner = self.cx.fn_def(m).self_ty.map(|t| self.cx.kind(t));
        matches!(owner, Some(TyKind::Adt(d, _)) if self.cx.adt_def(d).name == CLASS)
    }

    /// `ThrownValue`, its field `value` and that field's type, where an `err` can be one: `err` is
    /// `Error`, and the program throws a value that may be none.
    fn thrown_value_class(&mut self, err: TyId) -> Option<(DefId, u32, TyId)> {
        let root = self.cx.prelude_error()?;
        let is_root = matches!(self.cx.kind(err), TyKind::Adt(d, _) if d == root);
        if !is_root || !self.cx.std_used(USED) {
            return None;
        }
        let defs = self.cx.hir.all_defs();
        let named = |d: &hir::Def| matches!(d, hir::Def::Adt(a) if a.name == CLASS);
        let class = DefId(defs.iter().position(named)? as u32);
        let fields = &self.cx.adt_def(class).fields;
        let index = fields.iter().position(|f| f.name == "value")?;
        Some((class, index as u32, fields[index].ty))
    }
}
