//! The call sites of `Intrinsic::AnySet` / `AnySetIndex` (the slots are any_set.rs's) and
//! `Intrinsic::AnyIsArray`.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::{TAG_NUMBER, TAG_STRING};
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::any_nullish::NullKey;
use super::any_proxy::ProxyKey;
use super::any_set::{
    SLOT_SET, SLOT_SET_INDEX, ST_FN_GETTER_ONLY, ST_FN_READ_ONLY, ST_FN_REDEFINE, ST_FROZEN,
    ST_MISSING,
};
use super::any_try_set::{SLOT_TRY_SET, ST_SLOW};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The class id word of the `any` table of an array or tuple type (glue/vtable.rs): no class
/// has it, so `instanceof` is false, and `Array.isArray` compares one word.
pub(super) const ARRAY_ID: u64 = u64::MAX - 1;

/// How a write's key reaches the slot.
#[derive(Clone)]
pub(super) enum SetKey {
    /// The address of a string.
    Str(Operand),
    /// An `f64`.
    Num(Operand),
}

impl FnLower<'_, '_> {
    /// `AnySet` (`index`: `AnySetIndex`): `o[k] = v`. The receiver, the key and the value are
    /// evaluated in that order; a `null` / `undefined` receiver throws after them, as in
    /// JavaScript.
    pub(super) fn any_set(
        &mut self,
        o: &hir::Expr,
        k: &hir::Expr,
        v: &hir::Expr,
        index: bool,
    ) -> Operand {
        let unit = Operand::Const(crate::vir::Const::Unit, Ty::Unit);
        // A write must reach the object itself: an object type converted to `any` is then one
        // counted object, never a copy (`Cx::note_dyn_identity`).
        let any = self.cx.any_ty();
        self.cx.note_identity(any);
        self.cx.note_any_set();
        let (data, desc) = self.any_receiver(o);
        let kt = self.sub(k.ty);
        let kv = self.expr(k);
        // A number key by value; a string or `any` key by address.
        let kv = if index {
            self.rvalue_temp(Ty::F64, Rvalue::Use(kv))
        } else {
            let kp = self.place_of(kv, kt);
            self.addr(kp)
        };
        let vt = self.sub(v.ty);
        let vv = self.consume(v);
        if self.dead() {
            return unit;
        }
        let avt = self.cx.ty(vt);
        let buf = Place::local(self.temp(avt));
        self.assign(buf.clone(), Rvalue::Use(vv));
        let va = self.addr(buf);
        if index {
            self.any_set_at(&data, &desc, SetKey::Num(kv), va);
        } else if self.cx.is_dynamic(kt) {
            // An `any` key: a string names a member, a number an element.
            let kp = self.operand_place(kv, Ty::Ptr);
            let avt = self.cx.ty(kt);
            let kp = proj(&kp, Proj::Deref(avt));
            let kdata = Operand::Copy(proj(&kp, Proj::Field(0)));
            let kdesc = Operand::Copy(proj(&kp, Proj::Field(1)));
            let ktag = self.any_tag_of(kdesc);
            let (s_bb, n_bb, bad, done) = (
                self.new_block(),
                self.new_block(),
                self.new_block(),
                self.new_block(),
            );
            self.terminate(Terminator::Switch {
                value: ktag,
                cases: vec![(TAG_STRING as i128, s_bb), (TAG_NUMBER as i128, n_bb)],
                default: bad,
            });
            self.switch_to(s_bb);
            self.any_set_at(&data, &desc, SetKey::Str(kdata), va.clone());
            self.goto(done);
            self.switch_to(n_bb);
            let num = self.any_key_number(&kp);
            self.any_set_at(&data, &desc, SetKey::Num(num), va);
            self.goto(done);
            self.switch_to(bad);
            self.panic_msg(
                "TypeError: a key of this type is not supported through `any` yet (#924)",
            );
            self.terminate(Terminator::Unreachable);
            self.switch_to(done);
        } else {
            self.any_set_at(&data, &desc, SetKey::Str(kv), va);
        }
        unit
    }

    /// `o[k] = v` where the receiver `(data, desc)` and the key (a string's address or a number) are
    /// evaluated already (a key write of a generic body on `any`, key_any.rs).
    pub(super) fn any_set_named(
        &mut self,
        data: &Operand,
        desc: &Operand,
        key: SetKey,
        v: &hir::Expr,
    ) -> Operand {
        let unit = Operand::Const(crate::vir::Const::Unit, Ty::Unit);
        let any = self.cx.any_ty();
        self.cx.note_identity(any);
        self.cx.note_any_set();
        let vt = self.sub(v.ty);
        let vv = self.consume(v);
        if self.dead() {
            return unit;
        }
        let avt = self.cx.ty(vt);
        let buf = Place::local(self.temp(avt));
        self.assign(buf.clone(), Rvalue::Use(vv));
        let va = self.addr(buf);
        self.any_set_at(data, desc, key, va);
        unit
    }

    /// The null check, the slot call and the status check of a write with key `key`.
    fn any_set_at(&mut self, data: &Operand, desc: &Operand, key: SetKey, v: Operand) {
        let v_addr = v.clone();
        let done = self.proxy_branch(
            velt_common::std_key!(proxy_set),
            data,
            desc,
            |lw, obj, pty, r| {
                let pk = match &key {
                    SetKey::Str(k) => ProxyKey::Str(lw.copy_to_temp(k.clone(), Ty::Ptr)),
                    SetKey::Num(i) => ProxyKey::Num(lw.copy_to_temp(i.clone(), Ty::F64)),
                };
                lw.proxy_set_direct((obj, pty, r), pk, v.clone());
            },
        );
        // The `any` at `v`, which holds a setter's error after `ST_THREW`.
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let vp = proj(&self.operand_place(v_addr, Ty::Ptr), Proj::Deref(avt));
        let taken;
        let (st, k) = match &key {
            SetKey::Str(k) => {
                self.any_nullish_check_as(desc, NullKey::Str(k), Some(&vp));
                taken = self.any_set_refused(data, desc, &key, &vp);
                let args = vec![data.clone(), k.clone(), v];
                let st = self.any_slot(desc.clone(), SLOT_SET, args, vec![Ty::Ptr; 3]);
                (st, Some(k))
            }
            SetKey::Num(i) => {
                self.any_nullish_check_as(desc, NullKey::Num(i), Some(&vp));
                taken = self.any_set_refused(data, desc, &key, &vp);
                let args = vec![data.clone(), i.clone(), v];
                let p = vec![Ty::Ptr, Ty::F64, Ty::Ptr];
                (self.any_slot(desc.clone(), SLOT_SET_INDEX, args, p), None)
            }
        };
        let ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_OK, Ty::U8)),
        );
        let (good, bad) = (self.new_block(), self.new_block());
        self.branch(ok, good, bad);
        self.switch_to(bad);
        self.any_threw_check(&st, &vp, true);
        // A field of a frozen object (#2623): Node's `TypeError`, a runtime fault a `catch` of
        // this function takes (frozen_mark.rs `frozen_key_fault`).
        if let (Some(k), false) = (k, self.cx.hir.freezable().is_empty()) {
            let frozen = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_FROZEN, Ty::U8)),
            );
            let (fz, rest) = (self.new_block(), self.new_block());
            self.branch(frozen, fz, rest);
            self.switch_to(fz);
            self.frozen_key_fault(k);
            self.switch_to(rest);
        }
        // A function's property `Object.defineProperty` made refused the write (any_fn_props.rs).
        if let (Some(k), true) = (k, self.added_props()) {
            self.fn_prop_refused(&st, k);
        }
        let missing = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st, cint(ST_MISSING, Ty::U8)),
        );
        let (miss, other) = (self.new_block(), self.new_block());
        self.branch(missing, miss, other);
        self.switch_to(miss);
        let tail = ": an object of a fixed shape gets no new properties through `any` (#924)";
        match k {
            Some(k) => self.panic_with_key("TypeError: Cannot add property ", k, tail),
            None => self.panic_msg(&format!("TypeError: Cannot add an element{tail}")),
        }
        self.terminate(Terminator::Unreachable);
        self.switch_to(other);
        match k {
            Some(k) => self.panic_with_key(
                "TypeError: writing '",
                k,
                "' through `any` is not supported for this value yet (#924)",
            ),
            None => self.panic_msg(
                "TypeError: writing an element through `any` is not supported for this value yet (#924)",
            ),
        }
        self.terminate(Terminator::Unreachable);
        self.switch_to(good);
        if let Some(t) = taken {
            self.goto(t);
            self.switch_to(t);
        }
        self.proxy_join(done);
    }

    /// Before the write of the `any` at `vp` under `key` to the object `(data, desc)`, where a
    /// `catch` takes a `TypeError`: the object's own write (any_try_set.rs), and the `TypeError` of
    /// a value it can't hold (std's `writeRefusal`), which elsewhere stops the program in the
    /// conversion. The block returned goes on where the object took the value; the current one
    /// with the write every value takes. An element by its number is only asked of an array.
    fn any_set_refused(
        &mut self,
        data: &Operand,
        desc: &Operand,
        key: &SetKey,
        vp: &Place,
    ) -> Option<crate::vir::BlockId> {
        if !self.routes_view_refusal() {
            return None;
        }
        let hook = match key {
            SetKey::Str(_) => velt_common::std_hook!(any_write_refused),
            SetKey::Num(_) => velt_common::std_hook!(any_element_refused),
        };
        self.cx.std_hook_if_loaded(hook)?;
        self.cx.note_any_try_set();
        let (taken, rest) = (self.new_block(), self.new_block());
        let ka = match key {
            SetKey::Str(k) => k.clone(),
            SetKey::Num(_) => {
                let id = self.vtable_class_id(desc.clone());
                let array = Rvalue::Binary(BinOp::Eq, id, cint(ARRAY_ID as i128, Ty::U64));
                let array = self.rvalue_temp(Ty::Bool, array);
                let ask = self.new_block();
                self.branch(array, ask, rest);
                self.switch_to(ask);
                // (An array doesn't look at the key.)
                let none = self.str_lit("");
                self.operand_addr(none, Ty::Agg(crate::vir::STR_AGG))
            }
        };
        let va = self.addr(vp.clone());
        let args = vec![data.clone(), ka.clone(), va];
        let st = self.any_slot(desc.clone(), SLOT_TRY_SET, args, vec![Ty::Ptr; 3]);
        let refused = self.new_block();
        self.terminate(Terminator::Switch {
            value: st.clone(),
            cases: vec![(ST_OK, taken), (ST_UNSUPPORTED, rest), (ST_SLOW, rest)],
            default: refused,
        });
        self.switch_to(refused);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        // The object as an `any`, borrowed, and the value, dropped on the error's way out.
        let o = Place::local(self.temp(avt));
        self.assign(proj(&o, Proj::Field(0)), Rvalue::Use(data.clone()));
        self.assign(proj(&o, Proj::Field(1)), Rvalue::Use(desc.clone()));
        self.push_scope(super::ScopeKind::Block);
        self.own_place(vp.clone(), any);
        let (oa, va) = (self.addr(o), self.addr(vp.clone()));
        let (o, v) = (ty::Any::arg(oa), ty::Any::arg(va));
        let st = self.rvalue_temp(Ty::I32, Rvalue::Cast(st, Ty::I32));
        let st = ty::I32::arg(st);
        match key {
            SetKey::Str(_) => {
                hooks::any_write_refused(self, o, ty::Str::arg(ka), v, st).emit_thrown(self)
            }
            SetKey::Num(i) => {
                let i = ty::F64::arg(i.clone());
                hooks::any_element_refused(self, o, i, v, st).emit_thrown(self)
            }
        };
        self.pop_scope();
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(rest);
        Some(taken)
    }

    /// Node's `TypeError` for status `st` of a write of key `k` (a string's address) when it is one
    /// of a function's property that refused it (`ST_FN_READ_ONLY` and the two after it); on in
    /// a new block otherwise. Node's messages name the function by its source text, which Velt
    /// doesn't keep: these say `function`.
    fn fn_prop_refused(&mut self, st: &Operand, k: &Operand) {
        let refusals = [
            (
                ST_FN_READ_ONLY,
                "Cannot assign to read only property '",
                "' of function",
            ),
            (
                ST_FN_GETTER_ONLY,
                "Cannot set property ",
                " of function which has only a getter",
            ),
            (ST_FN_REDEFINE, "Cannot redefine property: ", ""),
        ];
        for (status, before, after) in refusals {
            let is = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, st.clone(), cint(status, Ty::U8)),
            );
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            self.type_error_key_fault(before, k, after);
            self.switch_to(no);
        }
    }

    /// Is `t` TypeScript's `object` (issue #926)?
    pub(super) fn is_object_ty(&self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Dyn(d, args) if args.is_empty() && Some(d) == self.cx.hir.object())
    }

    /// `Array.isArray(a)` on an `any`: its table's class id word is `ARRAY_ID`.
    pub(super) fn any_is_array(&mut self, a: &hir::Expr) -> Operand {
        let t: TyId = self.sub(a.ty);
        let v = self.expr(a);
        if self.dead() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let (_, desc) = self.any_parts(v, t);
        let id = self.vtable_class_id(desc);
        let want = cint(ARRAY_ID as i128, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, want))
    }
}
