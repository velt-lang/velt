//! The call sites of `Intrinsic::AnySet` / `AnySetIndex` (the slots are any_set.rs's) and
//! `Intrinsic::AnyIsArray`.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::{TAG_NUMBER, TAG_STRING};
use super::any_member::ST_OK;
use super::any_nullish::NullKey;
use super::any_proxy::ProxyKey;
use super::any_set::{
    SLOT_SET, SLOT_SET_INDEX, ST_FN_GETTER_ONLY, ST_FN_IN_WORKER, ST_FN_READ_ONLY, ST_FN_REDEFINE,
    ST_FROZEN, ST_FROZEN_ADD, ST_MISSING, ST_REFUSED,
};
use super::frozen_mark::{FROZEN_ADD, FROZEN_KEY};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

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

impl super::Cx<'_> {
    /// Does the program's own code have what refuses a write through `any`
    /// (`Construct::Refusals`)?
    pub(super) fn write_refusals(&self) -> bool {
        let index = velt_common::std_hooks::hook_index::write_refused;
        self.demands(index)
    }
}

/// One status per answer of a write: two of one number would swallow each other.
const _: () = {
    let all = [
        ST_MISSING,
        ST_FROZEN,
        ST_FN_READ_ONLY,
        ST_FN_GETTER_ONLY,
        ST_FN_REDEFINE,
        ST_FROZEN_ADD,
        ST_REFUSED,
        ST_FN_IN_WORKER,
    ];
    let mut i = 1;
    while i < all.len() {
        assert!(all[i - 1] < all[i], "two write statuses share a number");
        i += 1;
    }
};

impl FnLower<'_, '_> {
    /// `AnySet` (`index`: `AnySetIndex`): `o[k] = v`. The receiver, the key and the value are
    /// evaluated in that order; a `null` / `undefined` receiver throws after them, as in
    /// JavaScript. Of type `bool` (`ret`; std's `anyTrySet`), whether it was written: `false` where
    /// a frozen object or a key with only a getter refuses it; of type `string`,
    /// the message of the `TypeError` there.
    pub(super) fn any_set(
        &mut self,
        o: &hir::Expr,
        k: &hir::Expr,
        v: &hir::Expr,
        index: bool,
        ret: TyId,
    ) -> Operand {
        let answer = self.cx.ty(ret);
        let written = (answer != Ty::Unit).then(|| {
            let w = Place::local(self.temp(answer));
            let yes = match answer {
                Ty::Bool => Self::ctrue(),
                _ => self.str_lit(""),
            };
            self.assign(w.clone(), Rvalue::Use(yes));
            w
        });
        let unit = match &written {
            Some(w) => Operand::Copy(w.clone()),
            None => Operand::Const(crate::vir::Const::Unit, Ty::Unit),
        };
        let written = written.as_ref();
        self.cx.note_any_write(match &k.kind {
            hir::ExprKind::Lit(hir::Lit::Str(name)) if !index => Some(name),
            _ => None,
        });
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
        let vv = self.consume_for_member(v);
        if self.dead() {
            return unit;
        }
        let avt = self.cx.ty(vt);
        let buf = Place::local(self.temp(avt));
        self.assign(buf.clone(), Rvalue::Use(vv));
        let va = self.addr(buf);
        if index {
            self.any_set_at(&data, &desc, SetKey::Num(kv), va, written);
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
            self.any_set_at(&data, &desc, SetKey::Str(kdata), va.clone(), written);
            self.goto(done);
            self.switch_to(n_bb);
            let num = self.any_key_number(&kp);
            self.any_set_at(&data, &desc, SetKey::Num(num), va, written);
            self.goto(done);
            self.switch_to(bad);
            self.refuse_any("a key of this type is not supported through `any` yet (#924)");
            self.switch_to(done);
        } else {
            self.any_set_at(&data, &desc, SetKey::Str(kv), va, written);
        }
        match written {
            Some(w) if !self.answers_bool(w) => self.own_value(unit, ret),
            _ => unit,
        }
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
        self.cx.note_any_write(None);
        let vt = self.sub(v.ty);
        let vv = self.consume_for_member(v);
        if self.dead() {
            return unit;
        }
        let avt = self.cx.ty(vt);
        let buf = Place::local(self.temp(avt));
        self.assign(buf.clone(), Rvalue::Use(vv));
        let va = self.addr(buf);
        self.any_set_at(data, desc, key, va, None);
        unit
    }

    /// The null check, the slot call and the status check of a write with key `key`. `written`: made
    /// `false` where a frozen object refuses it, instead of the `TypeError`.
    fn any_set_at(
        &mut self,
        data: &Operand,
        desc: &Operand,
        key: SetKey,
        v: Operand,
        written: Option<&Place>,
    ) {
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
        let (st, k) = match &key {
            SetKey::Str(k) => {
                self.any_nullish_check_as(desc, NullKey::Str(k), Some(&vp));
                let args = vec![data.clone(), k.clone(), v];
                let st = self.any_slot(desc.clone(), SLOT_SET, args, vec![Ty::Ptr; 3]);
                (st, Some(k))
            }
            SetKey::Num(i) => {
                self.any_nullish_check_as(desc, NullKey::Num(i), Some(&vp));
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
        for status in [ST_FROZEN, ST_FROZEN_ADD] {
            if self.cx.hir.freezable().is_empty() {
                break;
            }
            let frozen = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, st.clone(), cint(status, Ty::U8)),
            );
            let (fz, rest) = (self.new_block(), self.new_block());
            self.branch(frozen, fz, rest);
            self.switch_to(fz);
            if written.is_some_and(|w| self.answers_bool(w)) {
                self.set_refused(written);
                self.goto(good);
                self.switch_to(rest);
                continue;
            }
            let k = match &key {
                SetKey::Str(k) => k.clone(),
                SetKey::Num(i) => {
                    let text = Place::local(self.temp(Ty::Agg(STR_AGG)));
                    self.float_text_into(i.clone(), text.clone());
                    self.addr(text)
                }
            };
            let (before, after) = match status {
                ST_FROZEN => FROZEN_KEY,
                _ => FROZEN_ADD,
            };
            match written {
                Some(w) => {
                    let (all, _, made) = self.key_message(before, &k, after);
                    self.assign(w.clone(), Rvalue::Use(Operand::Copy(Place::local(all))));
                    let str_ = self.cx.str_ty();
                    for m in made {
                        self.drop_glue(Place::local(m), str_);
                    }
                    self.goto(good);
                }
                None => self.type_error_key_fault(before, &k, after),
            }
            self.switch_to(rest);
        }
        self.any_set_refused(&st, &vp, written, good);
        // A function's property refused the write: one `Object.defineProperty` made, or one of the
        // app's in a worker (any_fn_props.rs).
        if let (Some(k), true) = (k, self.added_props() || self.installs_values()) {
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
            Some(k) => self.type_error_with_key("Cannot add property ", k, tail),
            None => self.not_added(&format!("Cannot add an element{tail}")),
        }
        self.switch_to(other);
        match k {
            Some(k) => {
                let (before, after) = (
                    "TypeError: writing '",
                    "' through `any` is not supported for this value yet (#924)",
                );
                self.throw_refused_key(before, k, after);
                if !self.dead() {
                    self.panic_with_key(before, k, after);
                }
            }
            None => self.refuse_any(
                "writing an element through `any` is not supported for this value yet (#924)",
            ),
        }
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(good);
        self.proxy_join(done);
    }

    /// The `TypeError` with the text `before` + the key at `k` + `after`: thrown to the `catch` of this
    /// function that takes it, else the end of the program. Ends the block.
    fn type_error_with_key(&mut self, before: &str, k: &Operand, after: &str) {
        let thrown = |lw: &mut Self| lw.throw_type_error_key(before, (k, None), after);
        if self.refusing_an_any(thrown) {
            return;
        }
        let (_, text, _) = self.key_message(&format!("TypeError: {before}"), k, after);
        self.uncaught_type_error_at(text);
    }

    /// [`Self::type_error_with_key`] of a known message.
    fn not_added(&mut self, msg: &str) {
        if !self.refusing_an_any(|lw| lw.throw_type_error(msg)) {
            self.uncaught_type_error(msg);
        }
    }

    /// Is the answer of a tried write at `w` a `bool`?
    fn answers_bool(&self, w: &Place) -> bool {
        self.locals[w.local.0 as usize].ty == Ty::Bool
    }

    /// `throw new TypeError(text)` of the message in the `any` at `text` (taken) to the `catch` of
    /// this function that takes it, ending the block; `false`, with nothing emitted, where none does.
    fn throw_write_refused(&mut self, text: Place) -> bool {
        let Some((_, te)) = self.type_error_routed() else {
            return false;
        };
        let Some(h) = (self.cx).std_hook_if_loaded(velt_common::std_hook!(write_refused)) else {
            return false;
        };
        let any = self.cx.any_ty();
        let fid = self.cx.func_for(h, vec![]);
        let str_ = self.cx.str_ty();
        let text = self.any_unbox(&text, any, str_);
        let at = self.operand_addr(text, Ty::Agg(STR_AGG));
        self.push_scope(super::ScopeKind::Block);
        // (`te`, or the one error type of every function.)
        let throws = self.cx.call_sig(h, &[]).1.or(Some(te));
        self.finish_call(crate::vir::Callee::Func(fid), vec![at], any, throws);
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.pop_scope();
        true
    }

    /// The `TypeError` with the message in the `any` at `text`, thrown to a `catch` of this function
    /// that takes it, or reported as uncaught. Ends the block.
    pub(super) fn write_refused(&mut self, text: &Place) {
        if !self.throw_write_refused(text.clone()) {
            // A string in an `any`: its data is the string's address.
            let text = Operand::Copy(proj(text, Proj::Field(0)));
            self.type_error_key_fault("", &text, "");
        }
    }

    /// `written`, a `bool`, made `false`.
    fn set_refused(&mut self, written: Option<&Place>) {
        if let Some(w) = written {
            let no = Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
            self.assign(w.clone(), Rvalue::Use(no));
        }
    }

    /// Where the status `st` is `ST_REFUSED`: Node's `TypeError` with the message `*v` holds, thrown
    /// to a `catch` of this function that takes it, or `written` made `false`, then on to `good`.
    fn any_set_refused(
        &mut self,
        st: &Operand,
        vp: &Place,
        written: Option<&Place>,
        good: crate::vir::BlockId,
    ) {
        if !self.cx.write_refusals() {
            return;
        }
        let is = Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_REFUSED, Ty::U8));
        let is = self.rvalue_temp(Ty::Bool, is);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        if let Some(w) = written {
            let any = self.cx.any_ty();
            if self.answers_bool(w) {
                self.drop_glue(vp.clone(), any);
                self.set_refused(written);
            } else {
                let str_ = self.cx.str_ty();
                let text = self.any_unbox(vp, any, str_);
                self.assign(w.clone(), Rvalue::Use(text));
            }
            self.goto(good);
        } else {
            self.write_refused(vp);
        }
        self.switch_to(no);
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
            (
                ST_FN_IN_WORKER,
                "Cannot set property '",
                "' of a function in a worker: each worker has its own copy of it",
            ),
        ];
        // The last is of a program that installs values on the workers, the others of one that
        // defines properties.
        let (defines, installs) = (self.added_props(), self.installs_values());
        for (status, before, after) in refusals {
            let wanted = match status {
                ST_FN_IN_WORKER => installs,
                _ => defines,
            };
            if !wanted {
                continue;
            }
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
