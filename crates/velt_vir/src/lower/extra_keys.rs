//! The keys an object has that its type lacks (#5360, `hir::Program::extra_keys`): an object of
//! a type a conversion from `any` builds keeps the source's other keys, as Node's object does, in
//! one more field after its order word, a nullable reference to std's `ExtraKeys`
//! (std/lang/hooks/extra_keys.velt), `null` while it has none. The fill sets it
//! (any_object_fill.rs, any_record.rs); the `any` slots of the type look a key their members
//! don't have up there before `Object.prototype` (any_glue.rs, any_has.rs, any_delete.rs,
//! any_set.rs). Static field reads and writes never touch it, and a type outside the set has no
//! such field.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::any_known_source::Known;
use super::extra_members::{ACCESSOR, CALL_USES_THIS, METHOD, READ_USES_THIS, ST_USES_THIS};
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, Cx, FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

/// The hook class whose objects hold the keys.
pub(super) const EXTRA_KEYS: &str = velt_common::std_hook!(extra_keys);

/// Where an extra key was found ([`FnLower::extras_find`]): at `index` of the `ExtraKeys` at
/// `keys`, or, where that is `null`, in the source object in the `any` at `src`.
pub(super) struct Found {
    keys: Place,
    index: Place,
    src: Place,
    /// Can it be in a source object (`Cx::extra_tags`)?
    tagged: bool,
    /// Its value was read already, wherever it is.
    read: bool,
}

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

    /// The class `ExtraKeys`.
    pub(super) fn extras_class(&mut self) -> Option<TyId> {
        match self.extras_ty().map(|t| self.kind(t)) {
            Some(TyKind::Option(cls, _)) => Some(cls),
            _ => None,
        }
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

    /// Types the program holds as `any` whose objects a conversion to `ty`, whose fields are
    /// `names`, tells by their table, and whether one can have a key `ty` lacks, now or later: a
    /// record, an object that keeps extra keys itself, or one whose type has another field.
    pub(super) fn extra_sources(&mut self, ty: TyId, names: &[String]) -> Vec<(TyId, bool)> {
        const MOST: usize = 8;
        let to = self.canon(ty);
        let hir = self.hir;
        let mut out: Vec<(TyId, bool)> = vec![];
        for &s in &hir.extra_sources {
            let s = self.canon(s);
            if s == to || out.iter().any(|(o, _)| *o == s) {
                continue;
            }
            let TyKind::Adt(d, args) = self.kind(s) else {
                continue;
            };
            let hir::Def::Adt(a) = hir.def(d) else {
                continue;
            };
            let own = |f: &hir::FieldDef| names.contains(&f.name);
            let more = if self.is_class(s) {
                // A record: one that is a view reads its keys elsewhere (record_view.rs).
                let string = args.first().map(|&k| self.kind(k)) == Some(TyKind::Str);
                if !string || self.record_view(s) {
                    continue;
                }
                true
            } else {
                !a.fields.iter().all(own) || self.keeps_extras(d)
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

    /// Drop the extra keys of the value at `place` of type `ty`, which is dropped field by field: no
    /// field that moves out of it takes them.
    pub(super) fn drop_extras(&mut self, place: &Place, ty: TyId) {
        if let Some(t) = self.cx.extras_part(ty) {
            if let Some(slot) = self.extras_place(place, ty) {
                self.drop_glue(slot, t);
            }
        }
    }

    /// Before element `i` of the array at `seen` (of type `arr`, elements `e`), a view's mirror of
    /// another array, is written back into that one after a write into it: its extra keys are set
    /// aside, so that it goes back as the type's fields alone. With them it would replace the
    /// original's element, the object they are read in, by a copy of it. What
    /// [`Self::extras_restore`] takes: where they were, and the field's content.
    pub(super) fn extras_aside(
        &mut self,
        (seen, arr): (&Place, TyId),
        i: &Operand,
        e: TyId,
    ) -> Option<(Place, Place)> {
        // In code shared by element types nothing writes into an element, only over it.
        if self.cx.is_ph(e) || self.cx.extras_slot(e).is_none() || self.cx.ty(e) != Ty::Ptr {
            return None;
        }
        // The address of the field, `null` for no such element.
        let at = Place::local(self.temp(Ty::Ptr));
        let held = Place::local(self.temp(Ty::Ptr));
        let null = || Rvalue::Use(cint(0, Ty::Ptr));
        self.assign(at.clone(), null());
        self.assign(held.clone(), null());
        let content = self.content(seen, arr);
        let len = Operand::Copy(proj(&content, Proj::Field(1)));
        let inside = Rvalue::Binary(BinOp::Lt, i.clone(), len);
        let inside = self.rvalue_temp(Ty::Bool, inside);
        let (there, done) = (self.new_block(), self.new_block());
        self.branch(inside, there, done);
        self.switch_to(there);
        let ep = self.elem_place(&content, i.clone(), e);
        let p = Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr));
        if let Some(slot) = self.extras_place(&p, e) {
            let a = self.addr(slot.clone());
            self.assign(at.clone(), Rvalue::Use(a));
            self.assign(held.clone(), Rvalue::Use(Operand::Copy(slot.clone())));
            self.assign(slot, null());
        }
        self.goto(done);
        self.switch_to(done);
        Some((at, held))
    }

    /// The extra keys [`Self::extras_aside`] set aside, back where they were.
    pub(super) fn extras_restore(&mut self, kept: Option<(Place, Place)>) {
        let Some((at, held)) = kept.filter(|_| !self.dead()) else {
            return;
        };
        let some = Rvalue::Binary(BinOp::Ne, Operand::Copy(at.clone()), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (there, done) = (self.new_block(), self.new_block());
        self.branch(some, there, done);
        self.switch_to(there);
        self.assign(
            proj(&at, Proj::Deref(Ty::Ptr)),
            Rvalue::Use(Operand::Copy(held)),
        );
        self.goto(done);
        self.switch_to(done);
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
    /// keys, found there; `null` where `known` says it is of a type that can have none. `None`, with `p` left as it is, when `ty` keeps
    /// none.
    pub(super) fn fill_extras(
        &mut self,
        (p, from): (&Place, TyId),
        ty: TyId,
        known: Option<&Known>,
    ) -> Option<Operand> {
        self.cx.extras_slot(ty)?;
        let out = Place::local(self.temp(Ty::Ptr));
        let done = self.new_block();
        // An object of a type whose keys are known: decided here, from its table alone.
        if let Some(known) = known {
            let tags = self.cx.extra_tags();
            let all = 0..known.types.len();
            self.each_known(known, all, done, |lw, i| {
                let (s, more) = known.types[i];
                let tag = tags.iter().find(|(_, t)| *t == s).map(|&(n, _)| n);
                let e = lw.known_extras((p, from), (more, tag));
                lw.assign(out.clone(), Rvalue::Use(e));
            });
        }
        let e = self.known_extras((p, from), (true, None));
        self.assign(out.clone(), Rvalue::Use(e));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// [`Self::fill_extras`] from an object of a known type: `more`, does it have keys the target
    /// lacks? `tag`: how the field says it points to one, when it can.
    fn known_extras(
        &mut self,
        (p, from): (&Place, TyId),
        (more, tag): (bool, Option<i128>),
    ) -> Operand {
        if !more {
            self.drop_glue(p.clone(), from);
            return cint(0, Ty::Ptr);
        }
        if let Some(n) = tag {
            // The object itself, moved into the field (extra_tags.rs).
            let data = Operand::Copy(proj(p, Proj::Field(0)));
            return self.extras_tagged(data, cint(n, Ty::U64));
        }
        let src = ty::Any::moved(self.addr(p.clone()));
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_from(self, Construct::ExtraKeys, src)
            .emit(self)
            .op();
        self.pop_scope();
        e
    }

    /// The names of the fields of the object type `ty`, in the order its objects list them: a new
    /// `string[]`, which the caller drops.
    fn own_names(&mut self, ty: TyId) -> Place {
        let names: Vec<String> = match self.plain_adt(ty) {
            Some((d, _)) => (self.cx.adt_def(d).fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            None => vec![],
        };
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let v = self.with_capacity(cint(names.len() as i128, Ty::U64), sa);
        let vt = self.cx.ty(sa);
        let out = Place::local(self.copy_to_temp(v, vt));
        let arr = self.content(&out, sa);
        for n in self.listed_names(ty, &names) {
            let n = self.str_lit(&n);
            self.push_value(&arr, str_, n);
        }
        out
    }

    /// Look `key` up among the extra keys of the object at `data` of type `ty`: the current
    /// block becomes the one where it is there, with where it is; returns the block where it is
    /// not (also where the object has none, or its type keeps none: then the current block,
    /// `None`). `value`: where a share of the value of a key in the source object goes
    /// ([`Self::extras_value`] gives that of a listed one).
    fn extras_find(
        &mut self,
        data: crate::vir::Local,
        key: crate::vir::Local,
        ty: TyId,
        value: Option<&Place>,
    ) -> Option<(Found, BlockId)> {
        self.cx.extras_slot(ty)?;
        let vp = self.any_value_place(data, ty);
        let ep = self.extras_place(&vp, ty)?;
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let at = Found {
            keys: Place::local(self.temp(Ty::Ptr)),
            index: Place::local(self.temp(Ty::I64)),
            src: Place::local(self.temp(avt)),
            tagged: !self.cx.extra_tags().is_empty(),
            read: false,
        };
        let (found, absent) = (self.new_block(), self.new_block());
        // Whether the source has the key is asked with `in`, whose tables a program that never
        // writes `in` has no other use for: there a read takes `undefined` for no key, which
        // reads the same but for a key named as one of `Object.prototype`'s.
        let ask_has = value.is_none() || self.cx.boxing.any_has;
        let k = |key| ty::Str::arg(Operand::Copy(Place::local(key)));
        // In the source object itself (extra_tags.rs).
        let looked = self.new_block();
        self.extras_source(e.clone(), looked, |lw, held, _| {
            lw.assign(at.src.clone(), Rvalue::Use(Operand::Copy(held)));
            lw.assign(at.keys.clone(), Rvalue::Use(cint(0, Ty::Ptr)));
            lw.assign(at.index.clone(), Rvalue::Use(cint(0, Ty::I64)));
            if let Some(out) = value {
                // A value read is there; `undefined` is one the key holds, or no key.
                let sa = lw.addr(at.src.clone());
                lw.push_scope(ScopeKind::Block);
                let v = hooks::extra_read(lw, Construct::ExtraKeys, ty::Any::arg(sa), k(key))
                    .emit_std(lw);
                lw.pop_scope();
                lw.store(out.clone(), v);
                let tag = lw.any_tag_of(Operand::Copy(proj(out, Proj::Field(1))));
                let undefined = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
                let some = Rvalue::Binary(BinOp::Ne, tag, undefined);
                let some = lw.rvalue_temp(Ty::Bool, some);
                if !ask_has {
                    return lw.branch(some, found, absent);
                }
                let ask = lw.new_block();
                lw.branch(some, found, ask);
                lw.switch_to(ask);
            }
            let has = lw.source_has(&at.src, key);
            lw.branch(has, found, absent);
        });
        let has = self.new_block();
        let some = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr)),
        );
        self.branch(some, has, absent);
        self.switch_to(has);
        if let (Some(out), false) = (value, ask_has) {
            // The value itself, `undefined` for no key.
            self.push_scope(ScopeKind::Block);
            let keys = ty::ExtraKeys::arg(e);
            let v = hooks::extra_get(self, Construct::ExtraKeys, keys, k(key)).emit_std(self);
            self.pop_scope();
            self.store(out.clone(), v);
            let tag = self.any_tag_of(Operand::Copy(proj(out, Proj::Field(1))));
            let undefined = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
            let some = Rvalue::Binary(BinOp::Ne, tag, undefined);
            let some = self.rvalue_temp(Ty::Bool, some);
            self.branch(some, found, absent);
            self.switch_to(found);
            return Some((Found { read: true, ..at }, absent));
        }
        self.push_scope(ScopeKind::Block);
        let i = hooks::extra_index(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e.clone()),
            k(key),
        )
        .emit(self)
        .op();
        self.pop_scope();
        self.assign(at.keys.clone(), Rvalue::Use(e));
        self.assign(at.index.clone(), Rvalue::Use(i));
        // Not read from here, where the keys are not `null`.
        for part in [0, 1] {
            let p = proj(&at.src, Proj::Field(part));
            self.assign(p, Rvalue::Use(cint(0, Ty::Ptr)));
        }
        let i = Operand::Copy(at.index.clone());
        let there = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, i, cint(-1, Ty::I64)));
        self.branch(there, found, absent);
        self.switch_to(found);
        Some((at, absent))
    }

    /// An `ExtraKeys` made for one question about the object in the `any` at `src`, which it
    /// shares; the caller drops it.
    fn source_keys(&mut self, src: &Place) -> Place {
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let held = self.share_value(Operand::Copy(src.clone()), any);
        let held = Place::local(self.copy_to_temp(held, vt));
        let held = ty::Any::moved(self.addr(held));
        self.push_scope(ScopeKind::Block);
        let e = hooks::extra_from(self, Construct::ExtraKeys, held)
            .emit(self)
            .op();
        self.pop_scope();
        Place::local(self.copy_to_temp(e, Ty::Ptr))
    }

    /// Has the object in the `any` at `src` the key `key`?
    fn source_has(&mut self, src: &Place, key: crate::vir::Local) -> Operand {
        let e = self.source_keys(src);
        self.push_scope(ScopeKind::Block);
        let i = hooks::extra_index(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(Operand::Copy(e.clone())),
            ty::Str::arg(Operand::Copy(Place::local(key))),
        )
        .emit(self)
        .op();
        self.pop_scope();
        let has = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, i, cint(-1, Ty::I64)));
        if let Some(t) = self.cx.extras_ty() {
            self.drop_glue(e, t);
        }
        has
    }

    /// `Object.keys` through `any` of the object at `vp` of type `ty`: the array at `have`, its
    /// type's keys it has, replaced by all its keys where it keeps others (`extraKeyNames`).
    pub(super) fn extras_list(&mut self, vp: &Place, ty: TyId, have: &Place) {
        let Some(ep) = self.extras_place(vp, ty) else {
            return;
        };
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let done = self.new_block();
        self.extras_source(e.clone(), done, |lw, held, _| {
            let made = lw.source_keys(&held);
            lw.extras_names(Operand::Copy(made.clone()), ty, have);
            if let Some(t) = lw.cx.extras_ty() {
                lw.drop_glue(made, t);
            }
        });
        let some = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let list = self.new_block();
        self.branch(some, list, done);
        self.switch_to(list);
        self.extras_names(e, ty, have);
        self.goto(done);
        self.switch_to(done);
    }

    /// The array at `have` replaced by `extraKeyNames` of it and the `ExtraKeys` `e`.
    fn extras_names(&mut self, e: Operand, ty: TyId, have: &Place) {
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let vt = self.cx.ty(sa);
        let own = self.own_names(ty);
        let [names, had] = [&own, have].map(|p| match vt {
            Ty::Ptr => Operand::Copy(p.clone()),
            _ => self.addr(p.clone()),
        });
        let all = Place::local(self.temp(vt));
        self.push_scope(ScopeKind::Block);
        hooks::extra_key_names(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::Array::<ty::Str>::arg(names),
            ty::Array::<ty::Str>::arg(had),
        )
        .emit_to(self, all.clone());
        self.pop_scope();
        self.drop_glue(own, sa);
        self.drop_glue(have.clone(), sa);
        self.assign(have.clone(), Rvalue::Use(Operand::Copy(all)));
    }

    /// A share of the value of the extra key `key` listed at `at` into `out`, or, where it is in
    /// the source object, the one `extras_find` read there.
    fn extras_value(&mut self, at: Found, key: crate::vir::Local, out: &Place) {
        let join = self.new_block();
        let e = Operand::Copy(at.keys);
        if at.tagged {
            let keys = self.new_block();
            let is = Rvalue::Binary(BinOp::Eq, e.clone(), cint(0, Ty::Ptr));
            let is = self.rvalue_temp(Ty::Bool, is);
            self.branch(is, join, keys);
            self.switch_to(keys);
        }
        self.push_scope(ScopeKind::Block);
        let v = hooks::extra_at(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::Str::arg(Operand::Copy(Place::local(key))),
            ty::I64::arg(Operand::Copy(at.index)),
        )
        .emit_std(self);
        self.pop_scope();
        self.store(out.clone(), v);
        self.goto(join);
        self.switch_to(join);
    }

    /// In the `AnyGet` slot body of object type `ty`, after its members: a share of the extra
    /// key `key` of the object at `data` into `out`, if it has one; on in a new block if not.
    pub(super) fn extras_get(
        &mut self,
        (data, key): (crate::vir::Local, crate::vir::Local),
        out: &Place,
        ty: TyId,
    ) {
        if self.cx.extras_slot(ty).is_some() && !self.cx.hir.source_members.is_empty() {
            let bits = self.extras_member((data, key), ty);
            self.refuse_member((&bits, READ_USES_THIS), |lw| lw.ret_status(ST_USES_THIS));
        }
        let Some((at, absent)) = self.extras_find(data, key, ty, Some(out)) else {
            return;
        };
        if !at.read {
            self.extras_value(at, key, out);
        }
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
        let Some((_, absent)) = self.extras_find(data, key, ty, None) else {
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
        let Some((_, absent)) = self.extras_find(data, key, ty, None) else {
            return;
        };
        let vp = self.any_value_place(data, ty);
        let Some(ep) = self.extras_place(&vp, ty) else {
            return;
        };
        let frozen = self.frozen_test(&vp, ty);
        self.unless_frozen(&frozen, |s| s.ret_status(super::any_delete::DEL_FALSE));
        self.extras_boxed(&ep);
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let str_ = self.cx.str_ty();
        let kp = self.deref_param(key, str_);
        self.push_scope(ScopeKind::Block);
        hooks::extra_delete(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::Str::shared(kp),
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
        // A program that calls nothing through `any` never runs this.
        if self.cx.extras_slot(ty).is_none() || !self.cx.calls_members() {
            return;
        }
        // A member of the source's: run there, unless it uses `this`.
        let bits = self.extras_member((data, key), ty);
        self.refuse_member((&bits, CALL_USES_THIS | READ_USES_THIS), |lw| {
            lw.any_drop_args(argv, 0, argc);
            lw.ret_status(ST_USES_THIS);
        });
        let Some((at, absent)) = self.extras_find(data, key, ty, None) else {
            return;
        };
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let held = Place::local(self.temp(vt));
        let (call, value) = (self.new_block(), self.new_block());
        let code = cint(METHOD | ACCESSOR, Ty::U8);
        let code = self.rvalue_temp(Ty::U8, Rvalue::Binary(BinOp::BitAnd, bits, code));
        let code = Rvalue::Binary(BinOp::Ne, code, cint(0, Ty::U8));
        let code = self.rvalue_temp(Ty::Bool, code);
        let (member, other) = (self.new_block(), self.new_block());
        self.branch(code, member, other);
        self.switch_to(member);
        self.extras_call_source(&at, [key, argv, argc, out], value);
        // A function it holds, or one written through `any`: called with this object as `this`.
        self.switch_to(other);
        self.goto(value);
        self.switch_to(value);
        if at.tagged {
            let none = Rvalue::Binary(BinOp::Eq, Operand::Copy(at.keys.clone()), cint(0, Ty::Ptr));
            let none = self.rvalue_temp(Ty::Bool, none);
            let (source, keys) = (self.new_block(), self.new_block());
            self.branch(none, source, keys);
            self.switch_to(source);
            let sa = self.addr(at.src.clone());
            let k = ty::Str::arg(Operand::Copy(Place::local(key)));
            self.push_scope(ScopeKind::Block);
            let v =
                hooks::extra_read(self, Construct::ExtraKeys, ty::Any::arg(sa), k).emit_std(self);
            self.pop_scope();
            self.store(held.clone(), v);
            self.goto(call);
            self.switch_to(keys);
        }
        let at = Found {
            tagged: false,
            ..at
        };
        self.extras_value(at, key, &held);
        self.goto(call);
        self.switch_to(call);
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

    /// [`Self::extras_call`] of a member of the source object, found at `at`: run on that object
    /// through its own `AnyCall` slot. Goes to `listed` for a key written through `any`.
    fn extras_call_source(
        &mut self,
        at: &Found,
        [key, argv, argc, out]: [crate::vir::Local; 4],
        listed: BlockId,
    ) {
        /// `ExtraKeys`' field holding the source.
        const SRC: u32 = 0;
        /// `extraIndex` of a key of the source's.
        const IN_SOURCE: i128 = -2;
        let Some(cls) = self.cx.extras_class() else {
            return self.goto(listed);
        };
        let e = Operand::Copy(at.keys.clone());
        let call = self.new_block();
        if at.tagged {
            let keys = self.new_block();
            let is = Rvalue::Binary(BinOp::Eq, e.clone(), cint(0, Ty::Ptr));
            let is = self.rvalue_temp(Ty::Bool, is);
            self.branch(is, call, keys);
            self.switch_to(keys);
        }
        let ep = Place::local(self.copy_to_temp(e, Ty::Ptr));
        let i = Operand::Copy(at.index.clone());
        let there = Rvalue::Binary(BinOp::Eq, i, cint(IN_SOURCE, Ty::I64));
        let there = self.rvalue_temp(Ty::Bool, there);
        let held = self.new_block();
        self.branch(there, held, listed);
        self.switch_to(held);
        let src = Operand::Copy(self.field_place(&ep, cls, SRC));
        self.assign(at.src.clone(), Rvalue::Use(src));
        self.goto(call);
        self.switch_to(call);
        let part = |i| Operand::Copy(proj(&at.src, Proj::Field(i)));
        let mut args = vec![part(0)];
        args.extend([key, argv, argc, out].map(|l| Operand::Copy(Place::local(l))));
        let tys = vec![Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(part(1), super::any_member::SLOT_CALL, args, tys);
        self.terminate(crate::vir::Terminator::Return(st));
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
        // A frozen object's keys are not written, nor any added (frozen_mark.rs).
        if let Some(frozen) = self.frozen_test(&vp, ty) {
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(frozen, yes, no);
            self.switch_to(yes);
            if let Some((_, absent)) = self.extras_find(data, key, ty, None) {
                self.any_set_refuse(v, super::any_set::ST_FROZEN);
                self.switch_to(absent);
            }
            self.any_set_refuse(v, super::any_set::ST_MISSING);
            self.switch_to(no);
        }
        if !self.cx.hir.source_members.is_empty() {
            let bits = self.extras_member((data, key), ty);
            self.refuse_member((&bits, ACCESSOR), |lw| {
                let any = lw.cx.any_ty();
                let vp = lw.any_out(v);
                lw.drop_glue(vp, any);
                lw.panic_with_key(
                    "TypeError: Cannot set property ",
                    &Operand::Copy(Place::local(key)),
                    " of an object converted from `any`: the object it was converted from has an \
                     accessor of that name",
                );
                lw.terminate(crate::vir::Terminator::Unreachable);
            });
        }
        self.extras_boxed(&ep);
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
        let e = ty::ExtraKeys::arg(e);
        hooks::extra_put(self, Construct::ExtraKeys, e, k, val()).emit(self);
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
