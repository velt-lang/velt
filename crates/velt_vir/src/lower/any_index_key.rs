//! A number key on an object through `any` (`t[5]`, `t[7] = v`): the member its text names, as in
//! JavaScript. An object whose type keeps the keys it lacks (extra_keys.rs) may have any such
//! key, and so may a record: the number is written out and looked up as a string key is. A fixed shape has only
//! the fields its type names with a number (`{ 7: "s" }`), which are compared as numbers.

use velt_sema::hir::TyId;

use super::any::SLOT_NUMBER;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{FnLower, ScopeKind};
use crate::vir::{
    self, BinOp, Callee, Const, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG,
};

impl FnLower<'_, '_> {
    /// The number an `any` key at `kp` holds (`ToNumber`; its tag is `number`).
    pub(super) fn any_key_number(&mut self, kp: &Place) -> Operand {
        let kdata = Operand::Copy(proj(kp, Proj::Field(0)));
        let kdesc = Operand::Copy(proj(kp, Proj::Field(1)));
        let f = self.dispatch(kdesc, SLOT_NUMBER);
        let out = Place::local(self.temp(Ty::F64));
        let callee = Callee::ptr(f, vec![Ty::Ptr], Ty::F64);
        self.call(callee, vec![kdata], Some(out.clone()), false);
        Operand::Copy(out)
    }

    /// In the `AnyIndex` or `AnySetIndex` slot body of the object type `ty`: `x[i]` of the
    /// object at `data` by the glue `g` of string keys (`AnyGet`, `AnySet`), whose last
    /// parameter is `last`. On in the current block where no field can have the key.
    pub(super) fn any_index_as_key(
        &mut self,
        g: Glue,
        (data, i, last): (vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let Some((d, _)) = self.plain_adt(ty) else {
            return;
        };
        let arg = |l: vir::Local| Operand::Copy(Place::local(l));
        let record = self.prelude_record(ty).is_some();
        if record || self.cx.extras_slot(ty).is_some() {
            let text = Place::local(self.temp(Ty::Agg(STR_AGG)));
            self.push_scope(ScopeKind::Block);
            match record {
                true => self.float_text_into(arg(i), text.clone()),
                false => hooks::extra_key_text(self, Construct::ExtraKeys, ty::F64::arg(arg(i)))
                    .emit_to(self, text.clone()),
            }
            self.pop_scope();
            let key = self.addr(text.clone());
            let st = self.direct_glue(g, ty, vec![arg(data), key, arg(last)]);
            let str_ = self.cx.str_ty();
            self.drop_glue(text, str_);
            let st = self.index_status(g, st);
            self.terminate(Terminator::Return(st));
            let on = self.new_block();
            self.switch_to(on);
            return;
        }
        let names: Vec<(f64, String)> = (self.cx.adt_def(d).fields.iter())
            .filter_map(|f| Some((number_key(&f.name)?, f.name.clone())))
            .collect();
        for (n, name) in names {
            let want = Operand::Const(Const::Float(n), Ty::F64);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, arg(i), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let key = self.str_lit(&name);
            let key = self.operand_addr(key, Ty::Agg(STR_AGG));
            let st = self.direct_glue(g, ty, vec![arg(data), key, arg(last)]);
            let st = self.index_status(g, st);
            self.terminate(Terminator::Return(st));
            self.switch_to(no);
        }
    }

    /// The status `st` of the glue `g` as `AnyIndex` or `AnySetIndex` answers it: a read by a
    /// number doesn't say whether the object has the key, which `AnyGet` does for a conversion.
    fn index_status(&mut self, g: Glue, st: Operand) -> Operand {
        match g {
            Glue::AnyGet => self.any_get_status(st),
            _ => st,
        }
    }
}

/// The number whose text the field name `name` is, for a whole number of up to 15 digits
/// (`"7"`, not `"07"`, `"1.5"` or `"-0"`).
fn number_key(name: &str) -> Option<f64> {
    let digits = name.strip_prefix('-').unwrap_or(name);
    let whole = !digits.is_empty()
        && digits.len() <= 15
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && name != "-0";
    whole.then(|| name.parse().ok()).flatten()
}
