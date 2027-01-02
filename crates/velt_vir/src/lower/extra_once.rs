//! The code that looks a key up among an object's extra keys (extra_keys.rs), reads, writes and deletes it:
//! once for the program, as the hidden field and the key are all it takes. Written out in the `any` slots of
//! each type that keeps such keys it was a third of them. An object without extra keys, as most are, is told
//! before the call.

use velt_sema::hir::TyKind;

use super::super::extra_tags::TAG;
use super::super::glue::Glue;
use super::super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::super::operand::proj;
use super::super::{cint, unit, FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The value of parameter `l`.
pub(super) fn param(l: Local) -> Operand {
    Operand::Copy(Place::local(l))
}

impl FnLower<'_, '_> {
    /// Looks `key` up among the extra keys `e` of an object: the current block becomes the one where it is there,
    /// with a share of its value in `value`, if that is given; returns the block where it is not, or the object
    /// has none. Those written through the object are asked here, and those that are the source object's still
    /// by the program's one function for it ([`Glue::ExtrasGet`], [`Glue::ExtrasHas`]).
    pub(super) fn extras_ask(&mut self, e: Operand, key: Local, value: Option<&Place>) -> BlockId {
        let (some, found, absent) = (self.new_block(), self.new_block(), self.new_block());
        let any = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let any = self.rvalue_temp(Ty::Bool, any);
        self.branch(any, some, absent);
        self.switch_to(some);
        if !self.cx.extra_tags().is_empty() {
            self.extras_ask_source(e.clone(), key, value, (found, absent));
        }
        let keys = ty::ExtraKeys::arg(e.clone());
        let k = ty::Str::arg(param(key));
        if let Some(out) = value.filter(|_| !self.cx.boxing.any_has.get()) {
            // (No `in` in the program: `extras_find_in` says why this is asked otherwise.)
            self.push_scope(ScopeKind::Block);
            let v = hooks::extra_get(self, Construct::ExtraKeys, keys, k).emit_std(self);
            self.pop_scope();
            self.store(out.clone(), v);
            let tag = self.any_tag_of(Operand::Copy(proj(out, Proj::Field(1))));
            let undefined = cint(super::super::any::TAG_UNDEFINED as i128, Ty::U64);
            let there = Rvalue::Binary(BinOp::Ne, tag, undefined);
            let there = self.rvalue_temp(Ty::Bool, there);
            self.branch(there, found, absent);
            self.switch_to(found);
            return absent;
        }
        self.push_scope(ScopeKind::Block);
        let i = hooks::extra_index(self, Construct::ExtraKeys, keys, k)
            .emit(self)
            .op();
        self.pop_scope();
        let i = Operand::Copy(Place::local(self.copy_to_temp(i, Ty::I64)));
        let there = Rvalue::Binary(BinOp::Ne, i.clone(), cint(-1, Ty::I64));
        let Some(out) = value else {
            let there = self.rvalue_temp(Ty::Bool, there);
            self.branch(there, found, absent);
            self.switch_to(found);
            return absent;
        };
        let (listed, other, held) = (self.new_block(), self.new_block(), self.new_block());
        let is = Rvalue::Binary(BinOp::Ge, i.clone(), cint(0, Ty::I64));
        let is = self.rvalue_temp(Ty::Bool, is);
        self.branch(is, listed, other);
        self.switch_to(listed);
        self.extras_listed((&e, i.clone()), out);
        self.goto(found);
        self.switch_to(other);
        let there = self.rvalue_temp(Ty::Bool, there);
        self.branch(there, held, absent);
        self.switch_to(held);
        self.push_scope(ScopeKind::Block);
        let (keys, k) = (ty::ExtraKeys::arg(e), ty::Str::arg(param(key)));
        let v =
            hooks::extra_at(self, Construct::ExtraKeys, keys, k, ty::I64::arg(i)).emit_std(self);
        self.pop_scope();
        self.store(out.clone(), v);
        self.goto(found);
        self.switch_to(found);
        absent
    }

    /// Where the hidden field `e` of an object points to its source object (extra_tags.rs): on to `found` with a
    /// share of the value of `key`, or to `absent`. On in a new block where it doesn't.
    fn extras_ask_source(
        &mut self,
        e: Operand,
        key: Local,
        value: Option<&Place>,
        (found, absent): (BlockId, BlockId),
    ) {
        let (source, keys) = (self.new_block(), self.new_block());
        let w = self.rvalue_temp(Ty::U64, Rvalue::Cast(e.clone(), Ty::U64));
        let tag = Rvalue::Binary(BinOp::BitAnd, w, cint(TAG, Ty::U64));
        let tag = self.rvalue_temp(Ty::U64, tag);
        let is = Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U64));
        let is = self.rvalue_temp(Ty::Bool, is);
        self.branch(is, source, keys);
        self.switch_to(source);
        let any = self.cx.any_ty();
        let there = match value {
            Some(out) => {
                let out = self.addr(out.clone());
                self.call_glue(Glue::ExtrasGet, any, vec![e, param(key), out])
            }
            None => self.call_glue(Glue::ExtrasHas, any, vec![e, param(key)]),
        };
        self.branch(there, found, absent);
        self.switch_to(keys);
    }

    /// The value at `*v` (owned) written to the key `key` of the object whose extra keys the field `ep` holds, or
    /// added to them: here where they are the object's own, else by the program's one function for it
    /// ([`Glue::ExtrasPut`]).
    pub(super) fn extras_write(&mut self, ep: Place, key: Local, v: Local) {
        let (rare, done) = (self.new_block(), self.new_block());
        let e = self.copy_to_temp(Operand::Copy(ep.clone()), Ty::Ptr);
        let e = param(e);
        let on = |lw: &mut Self, is: Operand, yes: bool| {
            let next = lw.new_block();
            let (a, b) = if yes { (next, rare) } else { (rare, next) };
            lw.branch(is, a, b);
            lw.switch_to(next);
        };
        let some = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        on(self, some, true);
        if !self.cx.extra_tags().is_empty() {
            let w = self.rvalue_temp(Ty::U64, Rvalue::Cast(e.clone(), Ty::U64));
            let tag = Rvalue::Binary(BinOp::BitAnd, w, cint(TAG, Ty::U64));
            let tag = self.rvalue_temp(Ty::U64, tag);
            let source = Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U64));
            let source = self.rvalue_temp(Ty::Bool, source);
            on(self, source, false);
        }
        let keys = ty::ExtraKeys::arg(e.clone());
        let shared = hooks::extra_shared(self, Construct::ExtraKeys, keys)
            .emit(self)
            .op();
        on(self, shared, false);
        self.push_scope(ScopeKind::Block);
        let str_ = self.cx.str_ty();
        let k = ty::Str::shared(self.deref_param(key, str_));
        let (e, v_) = (ty::ExtraKeys::arg(e), ty::Any::moved(param(v)));
        hooks::extra_put(self, Construct::ExtraKeys, e, k, v_).emit(self);
        self.pop_scope();
        self.goto(done);
        self.switch_to(rare);
        let ep = self.addr(ep);
        let any = self.cx.any_ty();
        self.call_glue(Glue::ExtrasPut, any, vec![ep, param(key), param(v)]);
        self.goto(done);
        self.switch_to(done);
    }

    /// The body of `g`, one of the glue functions of extra keys, whose parameters are `args`.
    pub(in crate::lower) fn extras_once_body(&mut self, g: Glue, args: &[Local]) {
        self.push_scope(ScopeKind::Block);
        match (g, args) {
            (Glue::ExtrasGet, &[e, key, out]) => {
                let any = self.cx.any_ty();
                let out = self.deref_param(out, any);
                let (at, absent) = self.extras_find_in((param(e), true), key, Some(&out));
                if !at.read {
                    self.extras_value(at, key, &out);
                }
                self.ret_there(absent);
            }
            (Glue::ExtrasHas, &[e, key]) => {
                let (_, absent) = self.extras_find_in((param(e), true), key, None);
                self.ret_there(absent);
            }
            (Glue::ExtrasRemove, &[ep, key]) => self.extras_remove_body(ep, key),
            (Glue::ExtrasPut, &[ep, key, v]) => self.extras_put_body(ep, key, v),
            _ => super::super::ice("glue of extra keys"),
        }
        self.scopes.pop();
    }

    /// A share of the value of the key at `i` of those written, of the extra keys `e`, into `out`: read from their
    /// list here.
    fn extras_listed(&mut self, (e, i): (&Operand, Operand), out: &Place) {
        let cls = self.cx.extras_class();
        let of = cls.map(|c| (c, self.cx.kind(c)));
        let Some((cls, TyKind::Adt(d, _))) = of else {
            super::super::ice("extra keys without `ExtraKeys`");
        };
        let fields = &self.cx.adt_def(d).fields;
        let Some(values) = fields.iter().position(|f| f.name == "values") else {
            super::super::ice("`ExtraKeys` has no `values`");
        };
        let values = values as u32;
        let at = Place::local(self.copy_to_temp(e.clone(), Ty::Ptr));
        let lt = self.cx.member_ty(cls, values);
        let list = self.field_place(&at, cls, values);
        let list = self.content(&list, lt);
        let any = self.cx.any_ty();
        let i = self.rvalue_temp(Ty::U64, Rvalue::Cast(i, Ty::U64));
        let value = self.elem_place(&list, i, any);
        let value = self.share_value(Operand::Copy(value), any);
        self.assign(out.clone(), Rvalue::Use(value));
    }

    /// Answers `true` here and `false` in `absent`.
    fn ret_there(&mut self, absent: BlockId) {
        let ret = |yes: bool| Terminator::Return(cint(i128::from(yes), Ty::Bool));
        self.terminate(ret(true));
        self.switch_to(absent);
        self.terminate(ret(false));
    }

    /// The hidden field at `ep`, made an `ExtraKeys` of the object's own where it holds one or a source object.
    fn extras_own_at(&mut self, ep: Local) -> (Place, Operand) {
        let ep = Place {
            local: ep,
            proj: vec![Proj::Deref(Ty::Ptr)].into(),
        };
        self.extras_boxed(&ep);
        self.extras_own(&ep);
        let e = self.copy_to_temp(Operand::Copy(ep.clone()), Ty::Ptr);
        (ep, Operand::Copy(Place::local(e)))
    }

    /// [`Glue::ExtrasRemove`]: `delete x.k` of the extra key `key`, which the object has.
    fn extras_remove_body(&mut self, ep: Local, key: Local) {
        let (_, e) = self.extras_own_at(ep);
        let str_ = self.cx.str_ty();
        let k = ty::Str::shared(self.deref_param(key, str_));
        let e = ty::ExtraKeys::arg(e);
        hooks::extra_delete(self, Construct::ExtraKeys, e, k).emit(self);
        self.terminate(Terminator::Return(unit()));
    }

    /// [`Glue::ExtrasPut`]: the value at `*v` (owned) written to the key `key` of the object, or added to it.
    fn extras_put_body(&mut self, ep: Local, key: Local, v: Local) {
        let (ep, e) = self.extras_own_at(ep);
        let str_ = self.cx.str_ty();
        let kp = self.deref_param(key, str_);
        let val = || ty::Any::moved(param(v));
        let (has, none) = (self.new_block(), self.new_block());
        let some = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        self.branch(some, has, none);
        self.switch_to(has);
        let k = ty::Str::shared(kp.clone());
        let e = ty::ExtraKeys::arg(e);
        hooks::extra_put(self, Construct::ExtraKeys, e, k, val()).emit(self);
        self.terminate(Terminator::Return(unit()));
        self.switch_to(none);
        let k = ty::Str::shared(kp);
        let made = hooks::extra_new(self, Construct::ExtraKeys, k, val())
            .emit(self)
            .op();
        self.assign(ep, Rvalue::Use(made));
        self.terminate(Terminator::Return(unit()));
    }
}
