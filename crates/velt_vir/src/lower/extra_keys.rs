//! The keys an object has that its type lacks (#5360, `hir::Program::extra_keys`): an object of
//! a type a conversion from `any` builds keeps the source's other keys, as Node's object does, in
//! one more field after its order word, a nullable reference to std's `ExtraKeys`
//! (std/lang/hooks/extra_keys.velt), `null` while it has none. The fill sets it
//! (any_object_fill.rs, any_record.rs); the `any` slots of the type look a key their members
//! don't have up there before `Object.prototype` (any_glue.rs, any_has.rs, any_delete.rs,
//! any_set.rs). Static field reads and writes never touch it, and a type outside the set has no
//! such field.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, Cx, FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

/// The hook class whose objects hold the keys.
const EXTRA_KEYS: &str = velt_common::std_hook!(extra_keys);

impl Cx<'_> {
    /// Does each object of `d` keep the keys its type lacks (module docs)?
    pub(super) fn keeps_extras(&self, d: DefId) -> bool {
        self.hir.extra_keys.binary_search(&d).is_ok()
    }

    /// The type of the field holding an object's extra keys: `ExtraKeys | null`.
    pub(super) fn extras_ty(&mut self) -> Option<TyId> {
        let d = self.std_hook_if_loaded(EXTRA_KEYS)?;
        let cls = self.intern(TyKind::Adt(d, vec![]));
        Some(self.intern(TyKind::Option(cls, hir::Nothing::Null)))
    }

    /// The type of the field holding the extra keys of an object of `t`, when it has one.
    pub(super) fn extras_part(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        if self.is_class(t) || !self.keeps_extras(d) {
            return None;
        }
        self.extras_ty()
    }

    /// The VIR field index of the extra keys of a struct / object value of `t`, when it keeps
    /// them: after the presence flags and the order word (`Cx::part_types`).
    pub(super) fn extras_slot(&mut self, t: TyId) -> Option<u32> {
        self.extras_part(t)?;
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return None;
        };
        let flags = a.fields.iter().filter(|f| f.presence).count() as u32;
        let stored = self
            .adt_field_tys(t)
            .into_iter()
            .filter(|&f| !self.is_unit(f))
            .count() as u32;
        let word = u32::from(self.per_object(d));
        Some(stored + flags + word)
    }
}

impl FnLower<'_, '_> {
    /// The field holding the extra keys of the value at `vp` of type `ty`, when it keeps them.
    pub(super) fn extras_place(&mut self, vp: &Place, ty: TyId) -> Option<Place> {
        let slot = self.cx.extras_slot(ty)?;
        if self.cx.proxiable(ty) {
            self.proxy_guard(vp);
        }
        let value = self.content(vp, ty);
        Some(proj(&value, Proj::Field(slot)))
    }

    /// The extra keys of a new object of `ty` that has none: `null`, when its type keeps them.
    pub(super) fn no_extras(&mut self, ty: TyId) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        Some(cint(0, Ty::Ptr))
    }

    /// The field names `names` of `ty` in the order its objects list them (key_order.rs), which
    /// [`Self::fill_extras`] compares the source's order with.
    pub(super) fn listed_names(&mut self, ty: TyId, names: &[String]) -> Vec<String> {
        let order = self.plain_adt(ty).and_then(|(d, _)| self.cx.key_order(d));
        match order.filter(|o| o.len() == names.len()) {
            Some(o) => (o.iter())
                .filter_map(|&i| names.get(i as usize).cloned())
                .collect(),
            None => names.to_vec(),
        }
    }

    /// The extra keys of an object of `ty` filled from the object or record the `any` with
    /// parts `data` and `desc` holds, whose type's fields are `names`: the source's other keys,
    /// `null` for none (`extraFill`). `None` when `ty` keeps none.
    pub(super) fn fill_extras(
        &mut self,
        (data, desc): (&Operand, &Operand),
        ty: TyId,
        names: &[String],
    ) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let src = Place::local(self.temp(avt));
        self.assign(proj(&src, Proj::Field(0)), Rvalue::Use(data.clone()));
        self.assign(proj(&src, Proj::Field(1)), Rvalue::Use(desc.clone()));
        let own: String = names.iter().map(|n| format!("{n}\0")).collect();
        let own = self.str_lit(&own);
        let oa = self.operand_addr(own, Ty::Agg(crate::vir::STR_AGG));
        let sa = self.addr(src);
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_fill(
            self,
            Construct::ExtraKeys,
            ty::Any::arg(sa),
            ty::Str::arg(oa),
        )
        .emit(self)
        .op();
        self.pop_scope();
        let l = self.copy_to_temp(e, Ty::Ptr);
        Some(Operand::Copy(Place::local(l)))
    }

    /// Look `key` up among the extra keys of the object at `data` of type `ty`: the current
    /// block becomes the one where it is there, with the `ExtraKeys` and the key's index; returns
    /// the block where it is not (also where the object has none, or its type keeps none: then
    /// the current block, `None`).
    pub(super) fn extras_find(
        &mut self,
        data: crate::vir::Local,
        key: crate::vir::Local,
        ty: TyId,
    ) -> Option<((Operand, Operand), BlockId)> {
        self.cx.extras_slot(ty)?;
        let vp = self.any_value_place(data, ty);
        let ep = self.extras_place(&vp, ty)?;
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let (has, absent) = (self.new_block(), self.new_block());
        let some = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr)),
        );
        self.branch(some, has, absent);
        self.switch_to(has);
        let k = ty::Str::arg(Operand::Copy(Place::local(key)));
        self.push_scope(ScopeKind::Block);
        let i = hooks::extra_index(self, Construct::ExtraKeys, ty::ExtraKeys::arg(e.clone()), k)
            .emit(self)
            .op();
        self.pop_scope();
        let i = self.rvalue_temp(Ty::I64, Rvalue::Use(i));
        let there = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, i.clone(), cint(-1, Ty::I64)),
        );
        let found = self.new_block();
        self.branch(there, found, absent);
        self.switch_to(found);
        Some(((e, i), absent))
    }

    /// In the `AnyGet` slot body of object type `ty`, after its members: a share of the extra
    /// key `key` of the object at `data` into `out`, if it has one; on in a new block if not.
    pub(super) fn extras_get(
        &mut self,
        (data, key): (crate::vir::Local, crate::vir::Local),
        out: &Place,
        ty: TyId,
    ) {
        let Some(((e, i), absent)) = self.extras_find(data, key, ty) else {
            return;
        };
        self.push_scope(ScopeKind::Block);
        let v = hooks::extra_at(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::I64::arg(i),
        )
        .emit_std(self);
        self.pop_scope();
        self.store(out.clone(), v);
        self.ret_status(super::any_member::ST_OK);
        self.switch_to(absent);
    }

    /// In the `AnyGet` slot body of object type `ty`, after its members: [`Self::extras_get`],
    /// then a property `defineProperty` added (any_added_props.rs `added_get`).
    pub(super) fn extra_or_added_get(
        &mut self,
        (data, key): (crate::vir::Local, crate::vir::Local),
        out: &Place,
        ty: TyId,
    ) {
        self.extras_get((data, key), out, ty);
        if self.added_props() {
            self.added_get(data, key, out);
        }
    }

    /// In the `AnyHas` slot body of object type `ty`, after its members: `yes` when the object
    /// at `data` has the extra key `key`; on in a new block if not.
    pub(super) fn extras_has(
        &mut self,
        (data, key): (crate::vir::Local, crate::vir::Local),
        ty: TyId,
        yes: i128,
    ) {
        let Some((_, absent)) = self.extras_find(data, key, ty) else {
            return;
        };
        self.ret_status(yes);
        self.switch_to(absent);
    }

    /// In the `AnyDelete` slot body of object type `ty`, after its members: `delete x.k` of the
    /// extra key `key` of the object at `data`, answering `yes`; on in a new block if it has
    /// none.
    pub(super) fn extras_delete(
        &mut self,
        (data, key): (crate::vir::Local, crate::vir::Local),
        ty: TyId,
        yes: i128,
    ) {
        let Some(((e, i), absent)) = self.extras_find(data, key, ty) else {
            return;
        };
        self.push_scope(ScopeKind::Block);
        hooks::extra_delete(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::I64::arg(i),
        )
        .emit(self);
        self.pop_scope();
        self.ret_status(yes);
        self.switch_to(absent);
    }

    /// In the `AnyCall` slot body of object type `ty`, after its members: `x.k(...)` of the
    /// extra key `key` of the object at `data`, called through the value's own apply slot (as a
    /// property `defineProperty` added is, any_added_props.rs `added_call`); the slot owns the
    /// arguments and writes `*out`. On in a new block if it has none.
    pub(super) fn extras_call(
        &mut self,
        (data, key, argv, argc, out): (
            crate::vir::Local,
            crate::vir::Local,
            crate::vir::Local,
            crate::vir::Local,
            crate::vir::Local,
        ),
        ty: TyId,
    ) {
        let Some(((e, i), absent)) = self.extras_find(data, key, ty) else {
            return;
        };
        self.push_scope(ScopeKind::Block);
        let v = hooks::extra_at(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::I64::arg(i),
        )
        .emit_std(self);
        self.pop_scope();
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let held = Place::local(self.copy_to_temp(v, vt));
        let (fd, fdesc) = self.any_parts(Operand::Copy(held.clone()), any);
        self.this_fn_method_call((&held, any, &fd, &fdesc), (data, argv, argc, out), ty);
        let a = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let a = vec![fd, a[0].clone(), a[1].clone(), a[2].clone()];
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(fdesc, super::any_member::SLOT_APPLY, a, p);
        self.drop_glue(held, any);
        self.terminate(crate::vir::Terminator::Return(st));
        self.switch_to(absent);
    }

    /// In the `AnySet` slot body of object type `ty`, after its members: the value at `*v`
    /// (owned) written to the key `key` the object at `data` has that its type lacks, or added
    /// to its extra keys, as Node's object takes a new key (where a type that keeps none refuses
    /// it, #924). Nothing for a type that keeps none.
    pub(super) fn extras_set(
        &mut self,
        (data, key, v): (crate::vir::Local, crate::vir::Local, crate::vir::Local),
        ty: TyId,
    ) {
        if self.cx.extras_slot(ty).is_none() {
            return;
        }
        let vp = self.any_value_place(data, ty);
        let Some(ep) = self.extras_place(&vp, ty) else {
            return;
        };
        let e = Operand::Copy(Place::local(
            self.copy_to_temp(Operand::Copy(ep.clone()), Ty::Ptr),
        ));
        let str_ = self.cx.str_ty();
        let kp = self.deref_param(key, str_);
        let val = || ty::Any::moved(Operand::Copy(Place::local(v)));
        let (has, none) = (self.new_block(), self.new_block());
        let some = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr)),
        );
        self.branch(some, has, none);
        self.switch_to(has);
        self.push_scope(ScopeKind::Block);
        let k = ty::Str::shared(kp.clone());
        hooks::extra_put(self, Construct::ExtraKeys, ty::ExtraKeys::arg(e), k, val()).emit(self);
        self.pop_scope();
        self.ret_status(super::any_member::ST_OK);
        self.switch_to(none);
        self.push_scope(ScopeKind::Block);
        let k = ty::Str::shared(kp);
        let made = hooks::extra_new(self, Construct::ExtraKeys, k, val())
            .emit(self)
            .op();
        self.pop_scope();
        self.assign(ep, Rvalue::Use(made));
        self.ret_status(super::any_member::ST_OK);
    }
}
