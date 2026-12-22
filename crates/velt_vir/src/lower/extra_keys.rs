//! The keys an object has that its type lacks (#5360, `hir::Program::extra_keys`): an object of
//! a type a conversion from `any` builds keeps the source's other keys, as Node's object does, in
//! one more field after its order word, a nullable reference to std's `ExtraKeys`
//! (std/lang/hooks/extra_keys.velt), `null` while it has none. The fill sets it
//! (any_object_fill.rs, any_record.rs); the `any` slots of the type look a key their members
//! don't have up there before `Object.prototype` (any_glue.rs, any_has.rs, any_delete.rs,
//! any_set.rs). Static field reads and writes never touch it, and a type outside the set has no
//! such field.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::glue::VtableKey;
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
        // In a program with proxies an object converted to a proxiable type is a view of it
        // (any_view.rs), which has every key: only a record's fill (any_record.rs) builds one.
        if self.boxing.proxies_anywhere && self.proxiable(t) && !self.hir.record_fills {
            return None;
        }
        self.extras_ty()
    }

    /// The object types the program holds as `any` whose objects always give an object of `ty`,
    /// whose fields are `names`, extra keys (`true`) or never do
    /// (`false`): a few of them, which a conversion tells by their table instead of listing the
    /// object's keys. An object of any other type is asked (`extraFill`).
    fn extra_sources(&mut self, ty: TyId, names: &[String]) -> Vec<(TyId, bool)> {
        const MOST: usize = 4;
        let to = self.canon(ty);
        let hir = self.hir;
        let mut out: Vec<(TyId, bool)> = vec![];
        for &s in &hir.extra_sources {
            let s = self.canon(s);
            if s == to || out.iter().any(|(o, _)| *o == s) {
                continue;
            }
            let TyKind::Adt(d, _) = self.kind(s) else {
                continue;
            };
            let hir::Def::Adt(a) = hir.def(d) else {
                continue;
            };
            let own = |f: &hir::FieldDef| names.contains(&f.name);
            let more = if a
                .fields
                .iter()
                .any(|f| !own(f) && !f.optional && !f.presence)
            {
                true
            } else if a.fields.iter().all(own) && !self.keeps_extras(d) {
                false
            } else {
                continue;
            };
            out.push((s, more));
            if out.len() == MOST {
                break;
            }
        }
        out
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

    /// The extra keys of an object of `ty`, whose type's fields are `names`, filled from the
    /// object or record the `any` at `p` (of type `from`, taken here) holds: the source's other
    /// keys, `null` for none (`extraFill`). `None`, with `p` left as it is, when `ty` keeps
    /// none.
    pub(super) fn fill_extras(
        &mut self,
        (p, from): (&Place, TyId),
        ty: TyId,
        names: &[String],
    ) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let out = Place::local(self.temp(Ty::Ptr));
        let done = self.new_block();
        // An object of a type whose keys are known: decided here, from its table alone.
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        for (s, more) in self.cx.extra_sources(ty, names) {
            let want = self.vtable_addr(VtableKey::Impl(imp, s));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let e = match more {
                false => {
                    self.drop_glue(p.clone(), from);
                    cint(0, Ty::Ptr)
                }
                true => {
                    let src = ty::Any::moved(self.addr(p.clone()));
                    self.push_scope(ScopeKind::Block);
                    let e = hooks::extra_from(self, Construct::ExtraKeys, src)
                        .emit(self)
                        .op();
                    self.pop_scope();
                    e
                }
            };
            self.assign(out.clone(), Rvalue::Use(e));
            self.goto(done);
            self.switch_to(no);
        }
        let oa = self.own_names(names);
        let src = ty::Any::moved(self.addr(p.clone()));
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_fill(self, Construct::ExtraKeys, src, ty::Str::arg(oa))
            .emit(self)
            .op();
        self.pop_scope();
        self.assign(out.clone(), Rvalue::Use(e));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// The address of the string std's hooks take a type's field names in, each followed by a
    /// NUL.
    fn own_names(&mut self, names: &[String]) -> Operand {
        let own: String = names.iter().map(|n| format!("{n}\0")).collect();
        let own = self.str_lit(&own);
        self.operand_addr(own, Ty::Agg(crate::vir::STR_AGG))
    }

    /// [`Self::own_names`] of the object type `ty`, in the order its objects list them.
    fn own_names_of(&mut self, ty: TyId) -> Operand {
        let names: Vec<String> = match self.plain_adt(ty) {
            Some((d, _)) => (self.cx.adt_def(d).fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            None => vec![],
        };
        let listed = self.listed_names(ty, &names);
        self.own_names(&listed)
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
            ty::Str::arg(Operand::Copy(Place::local(key))),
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
        let Some(((e, _), absent)) = self.extras_find(data, key, ty) else {
            return;
        };
        let own = self.own_names_of(ty);
        self.push_scope(ScopeKind::Block);
        hooks::extra_delete(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::Str::arg(own),
            ty::Str::arg(Operand::Copy(Place::local(key))),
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
            ty::Str::arg(Operand::Copy(Place::local(key))),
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
        let own = ty::Str::arg(self.own_names_of(ty));
        self.push_scope(ScopeKind::Block);
        let k = ty::Str::shared(kp.clone());
        let e = ty::ExtraKeys::arg(e);
        hooks::extra_put(self, Construct::ExtraKeys, e, own, k, val()).emit(self);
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
