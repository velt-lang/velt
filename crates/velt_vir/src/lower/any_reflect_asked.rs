//! Which questions the reflection slot of the `any` tables answers (any_reflect.rs): what kind a value
//! is always, the rest where the program asks it of some `any`. Each type held as `any` has the code
//! of every answer, and the one for `toJSON` brings std's JSON of a proxy with it.

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::{
    cint, Entries, FnLower, Hook, MAP_SIZE, NAMED_SIZE, OP_HOOK, OP_INFO, OP_VALUE, SIZE_KEY, THREW,
};
use crate::vir::{self, Operand, Place, Rvalue, Ty};

impl super::super::Cx<'_> {
    /// Does the slot answer `op`: does code of the program ask it of some `any` (from the pass
    /// before)? `velt dev` has all answers, so that an edit that asks the first is no new start.
    pub(super) fn reflect_asked(&self, op: i128) -> bool {
        let b = &self.boxing;
        let asked = match op {
            OP_INFO => return true,
            OP_VALUE => b.reflect_values.get(),
            OP_HOOK => b.reflect_hooks.get(),
            _ => b.reflect_names.get(),
        };
        asked || self.jit || self.glue_slots.keep_all
    }
}

impl FnLower<'_, '_> {
    /// Answers `OP_HOOK`: what the `toJSON` of `ty` returns, or what stands for it (module docs).
    pub(super) fn reflect_hook(
        &mut self,
        (data, text): (vir::Local, vir::Local),
        ty: TyId,
        entries: &Entries,
        tp: &Place,
        vp: &Place,
    ) {
        if self.is_proxy(ty) {
            // A proxy: the value its traps give in Node's order (`Proxy[PROXY_JSON]`).
            let r = self.proxy_receiver(data, ty);
            let any = self.cx.any_ty();
            let key = velt_common::std_key!(proxy_json);
            let threw = cint(THREW, Ty::U64);
            if !self.proxy_invoke_catching(key, (data, ty), vec![(r, any)], vp, threw) {
                self.any_nothing_into(Nothing::Undefined, vp);
            }
            return self.ret_u64(0);
        }
        // Only a program that compares sets or keyed maps (velt_sema `ANY_COLLECTIONS`), or maps
        // by name that list an entry `""` holding `undefined` (`NAMED_SIZE`), asks.
        let asked = self.cx.std_used(velt_sema::ANY_COLLECTIONS) || self.cx.std_used(NAMED_SIZE);
        if let (Entries::Map { record, map, .. }, true) = (entries, asked) {
            // A `Map` or `Record` with string keys asked for `SIZE_KEY`: its live entries' count,
            // which tells a live entry of the key `""` holding `undefined` from a deleted one (both
            // list as `""`; std/lang/equal/collections.velt and by_name.velt).
            let other = self.on_key(text, SIZE_KEY);
            let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
            let (mp, map) = self.reflect_map(data, ty, (*record, *map), |lw| {
                let n = Rvalue::Cast(cint(0, Ty::U64), Ty::F64);
                let n = lw.rvalue_temp(Ty::F64, n);
                lw.reflect_box(n, f64_, vp, false);
                lw.ret_u64(0);
            });
            let n = Operand::Copy(self.field_place(&mp, map, MAP_SIZE));
            let n = self.rvalue_temp(Ty::F64, Rvalue::Cast(n, Ty::F64));
            self.reflect_box(n, f64_, vp, false);
            self.ret_u64(0);
            self.switch_to(other);
        }
        match self.hook(ty, Hook::ToJson) {
            Some(m) => {
                let obj = self.any_value_place(data, ty);
                let key = tp.clone();
                let obj = Operand::Copy(obj);
                let any = self.cx.any_ty();
                match self.hook_throws(m, ty) {
                    Some(e) => {
                        let threw = cint(THREW, Ty::U64);
                        let rty = self.hook_result(m, ty);
                        let v = self.call_catching_as(e, vp, threw, vec![], |lw| {
                            let (res, _) = lw.call_hook(m, obj, ty, Some(&key));
                            Operand::Copy(res)
                        });
                        self.any_into(v, rty, any, vp);
                    }
                    None => {
                        let (res, rty) = self.call_hook(m, obj, ty, Some(&key));
                        self.any_into(Operand::Copy(res), rty, any, vp);
                    }
                }
            }
            None => self.any_nothing_into(Nothing::Undefined, vp),
        }
        self.ret_u64(0);
    }
}
