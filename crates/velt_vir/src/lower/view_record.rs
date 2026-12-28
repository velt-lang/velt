//! `v.f` where `v` is a view of a `Record<string, V>` (`(r as unknown as { f: V }).f`,
//! velt_sema `record_cast_views`) and the field's type is `V`, or `V | undefined`: the record's
//! `[RECORD_GET]`, called directly. The `get` of a proxy (`Glue::ProxyGet`) gives the same, by way
//! of an `any` key and an `any` value.
//!
//! `v.f` where the record is of `any`s, as `JSON.parse` makes them (`r as { f: number }`): the entry is
//! found by its key alone (the record's `[RECORD_PLACE]`, once for the program in `Glue::RecordNear`),
//! and where the value is exactly of the field's type, or the nothing it may be, it is read in place.
//! Any other value is the `get`'s. Nothing is remembered from one read to the next, so no read
//! writes.

use velt_sema::hir::{Nothing, TyId, TyKind};

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::glue::{Glue, VtableKey};
use super::operand::proj;
use super::{cint, FnLower, Work};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The types whose objects may be a view at `to`, also in a program where any conversion makes
    /// one (as opposed to `view_sources`).
    pub(super) fn viewed_as(&mut self, to: TyId) -> Vec<TyId> {
        super::record::answer("viewed_as", to, |o| {
            let pairs = self.cx.object_view_pairs(o);
            (pairs.into_iter().filter(|p| p.1 == to))
                .map(|p| p.0)
                .collect::<Vec<_>>()
        })
    }

    /// In the read of field `name` (of type `fty`) of the untagged proxy `u` at type `bty`: where
    /// it is a view of a record as above, the entry's value, owned, into `out`, and on to the block
    /// given; anything else, a missing entry of a field that must be there too, goes on in the
    /// current block.
    pub(super) fn view_record_read(
        &mut self,
        u: &Operand,
        (bty, fty): (TyId, TyId),
        name: &str,
        out: &Place,
    ) -> Option<vir::BlockId> {
        let done = self.new_block();
        let mut any = false;
        let to = self.cx.canon(bty);
        for from in self.viewed_as(to) {
            let Some(get) = self.record_get_direct(from) else {
                continue;
            };
            let ret = self.cx.canon(get.ret);
            let whole = ret == self.cx.canon(fty);
            let held = match self.cx.kind(get.ret) {
                TyKind::Option(v, _) => self.cx.canon(v) == self.cx.canon(fty),
                _ => false,
            };
            if !whole && !held {
                continue;
            }
            let Some(table) = self.any_table_of(from) else {
                continue;
            };
            any = true;
            let target = self.view_target_place(u);
            let desc = Operand::Copy(proj(&target, Proj::Field(1)));
            // Not a proxy of a record, whose traps answer.
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
            let view = self.is_object_view(u);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, is, view));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let data = Operand::Copy(proj(&target, Proj::Field(0)));
            let data = self.copy_to_temp(data, Ty::Ptr);
            let this = self.any_this(data, from);
            let key = self.str_lit(name);
            let key = Place::local(self.copy_to_temp(key, Ty::Agg(vir::STR_AGG)));
            let str_ = self.cx.str_ty();
            let v = self.invoke_ready(&get, this, vec![(key, str_)]);
            let p = self.place_of(v, get.ret);
            if whole {
                self.assign(out.clone(), Rvalue::Use(Operand::Copy(p)));
                self.goto(done);
            } else {
                let there = self.option_present(&p, get.ret);
                let some = self.new_block();
                self.branch(there, some, no);
                self.switch_to(some);
                let payload = self.some_payload(&p, get.ret);
                self.assign(out.clone(), Rvalue::Use(Operand::Copy(payload)));
                self.goto(done);
            }
            self.switch_to(no);
        }
        any.then_some(done)
    }

    /// In the glue of a read through a proxy (`proxy`, untagged) of the member whose name is at `key`,
    /// into `out`: where it is a view of a record as `JSON.parse` makes them and the entry's value
    /// exactly of the type `fty` (of a `T | null`: a `T`, or the nothing), that value and the return of
    /// `hit`. Anything else goes on.
    pub(super) fn near_read(
        &mut self,
        [proxy, key, out]: [vir::Local; 3],
        fty: TyId,
        hit: Operand,
    ) {
        // (Of a `T | null`, a value that is a `T`.)
        let of = match self.cx.kind(fty) {
            TyKind::Option(of, _) => of,
            _ => fty,
        };
        let kind = self.cx.kind(of);
        let whole = matches!(kind, TyKind::Str | TyKind::Float(_) | TyKind::Bool);
        if !whole || self.cx.boxed(of) || self.records_viewed().is_none() {
            return;
        }
        let Some(table) = self.any_table_of(of) else {
            return;
        };
        let other = self.new_block();
        let u = Operand::Copy(Place::local(proxy));
        let view = self.is_object_view(&u);
        self.when(view, other);
        let target = self.view_target_place(&u);
        let [data, desc] = [0, 1].map(|i| Operand::Copy(proj(&target, Proj::Field(i))));
        let key = Operand::Copy(Place::local(key));
        let Some(at) = self.record_near((&data, &desc), key) else {
            super::ice("a record viewed that finds no entry");
        };
        let found = self.non_null(Operand::Copy(Place::local(at)));
        self.when(found, other);
        let any = self.cx.any_ty();
        let held = self.deref_param(at, any);
        let desc = Operand::Copy(proj(&held, Proj::Field(1)));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), table));
        let to = self.deref_param(out, fty);
        let (own, nothing) = (self.new_block(), self.new_block());
        self.branch(is, own, nothing);
        self.switch_to(nothing);
        if let TyKind::Option(_, n) = self.cx.kind(fty) {
            let tag = self.any_tag_of(desc);
            let (op, last) = match (n.has_null(), n.has_undefined()) {
                (true, true) => (BinOp::Le, TAG_NULL),
                (true, _) => (BinOp::Eq, TAG_NULL),
                _ => (BinOp::Eq, TAG_UNDEFINED),
            };
            let is = Rvalue::Binary(op, tag, cint(last as i128, Ty::U64));
            let is = self.rvalue_temp(Ty::Bool, is);
            self.when(is, other);
            let none = self.none_value(fty);
            self.assign(to.clone(), Rvalue::Use(none));
            self.terminate(Terminator::Return(hit.clone()));
        } else {
            self.goto(other);
        }
        self.switch_to(own);
        let vt = self.cx.ty(of);
        let data = self.operand_place(Operand::Copy(proj(&held, Proj::Field(0))), Ty::Ptr);
        let mut value = proj(&data, Proj::Deref(vt));
        if matches!(kind, TyKind::Str) {
            self.cx.note_share(of);
            let own = Place::local(self.temp(vt));
            self.str_share_local(value, own.clone());
            value = own;
        }
        let mut value = Operand::Copy(value);
        if of != fty {
            value = self.some_of(fty, value);
        }
        self.assign(to, Rvalue::Use(value));
        self.terminate(Terminator::Return(hit));
        self.switch_to(other);
    }

    /// `Record<string, any>`, where an object of it may be a view and nothing but its entries answers a
    /// read (no property defined on one, `record_get_direct`).
    fn records_viewed(&mut self) -> Option<TyId> {
        let rec = self.record_of_any()?;
        let rec = self.cx.canon(rec);
        self.record_get_direct(rec)?;
        super::record::answer("records_viewed", rec, |o| {
            let pairs = self.cx.object_view_pairs(o);
            pairs.into_iter().any(|p| p.0 == rec)
        })
        .then_some(rec)
    }

    /// Where the value of the key whose text is at `key` lies, of the object an `any` (`data`, `desc`)
    /// holds, an `undefined` where the record has no such key: null where the entries of a record don't
    /// tell. `None` in a program that views none.
    pub(super) fn record_near(
        &mut self,
        (data, desc): (&Operand, &Operand),
        key: Operand,
    ) -> Option<vir::Local> {
        let rec = self.records_viewed()?;
        let f = self.cx.func(Work::Glue(Glue::RecordNear, rec));
        let at = self.temp(Ty::Ptr);
        let args = vec![data.clone(), desc.clone(), key];
        self.call(Callee::Func(f), args, Some(Place::local(at)), false);
        Some(at)
    }

    /// The address of an `undefined` held as an `any`, which nothing writes.
    fn undefined_static(&mut self) -> Operand {
        let bool_ = self.cx.intern(TyKind::Bool);
        let t = self.cx.intern(TyKind::Option(bool_, Nothing::Undefined));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let data = vir::Const::Static(self.cx.undefined_box());
        let Operand::Const(table, _) = self.vtable_addr(VtableKey::Impl(imp, t)) else {
            super::ice("a table that is no constant")
        };
        let id = vir::StaticId(self.cx.statics.len() as u32);
        self.cx.statics.push(vir::StaticData {
            bytes: vec![0; 16],
            align: 8,
            relocs: vec![(0, data), (8, table)],
            mutable: None,
            ..Default::default()
        });
        Operand::Const(vir::Const::Static(id), Ty::Ptr)
    }

    /// `Glue::RecordNear` of the record type `rec`: [`Self::record_near`].
    pub(super) fn record_near_glue(&mut self, [data, desc, key]: [vir::Local; 3], rec: TyId) {
        let none = self.new_block();
        let table = self.any_table_of(rec);
        let table = table.unwrap_or_else(|| super::ice("a record held as an `any` without one"));
        let desc = Operand::Copy(Place::local(desc));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        self.when(is, none);
        let this = self.any_this(data, rec);
        let r = self.place_of(this, rec);
        let TyKind::Adt(d, targs) = self.cx.kind(rec) else {
            super::ice("a record that is no class")
        };
        let find = self.class_method(d, velt_common::std_key!(record_place));
        let i = Place::local(self.temp(Ty::I64));
        let args = vec![Operand::Copy(r.clone()), Operand::Copy(Place::local(key))];
        self.call_plain(find, targs, args, Some(i.clone()));
        let found = Rvalue::Binary(BinOp::Ge, Operand::Copy(i.clone()), cint(0, Ty::I64));
        let found = self.rvalue_temp(Ty::Bool, found);
        let absent = self.new_block();
        self.when(found, absent);
        let held = self.cx.adt_field_tys(rec)[0];
        let TyKind::Option(map, _) = self.cx.kind(held) else {
            super::ice("a record whose map is always there")
        };
        let entries = self.unguarded_field_place(&r, rec, 0);
        let some = self.option_is_some(&entries, held);
        self.when(some, none);
        let m = self.some_payload(&entries, held);
        let values = (self.field_named(map, "entryValues"))
            .unwrap_or_else(|| super::ice("a map without `entryValues`"));
        let list = self.cx.member_ty(map, values);
        let slot_t = self.elem_ty(list);
        let values = self.unguarded_field_place(&m, map, values);
        let values = self.content(&values, list);
        let nth = Rvalue::Cast(Operand::Copy(i.clone()), Ty::U64);
        let nth = self.rvalue_temp(Ty::U64, nth);
        let slot = self.elem_place(&values, nth, slot_t);
        let any = self.cx.any_ty();
        let slot = match self.cx.canon(slot_t) == self.cx.canon(any) {
            true => slot,
            false => {
                let live = self.option_is_some(&slot, slot_t);
                self.when(live, none);
                self.some_payload(&slot, slot_t)
            }
        };
        let at = self.addr(slot);
        self.terminate(Terminator::Return(at));
        self.switch_to(absent);
        let has_none = Rvalue::Binary(BinOp::Eq, Operand::Copy(i), cint(-1, Ty::I64));
        let has_none = self.rvalue_temp(Ty::Bool, has_none);
        self.when(has_none, none);
        let undefined = self.undefined_static();
        self.terminate(Terminator::Return(undefined));
        self.switch_to(none);
        self.terminate(Terminator::Return(cint(0, Ty::Ptr)));
    }

    /// What the untagged proxy `u` stands for: its `any`, in place.
    fn view_target_place(&mut self, u: &Operand) -> Place {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#target");
        self.proxy_hot_place(u, pty, i)
    }

    /// Is the untagged proxy `u` a view, without traps of its own?
    fn is_object_view(&mut self, u: &Operand) -> Operand {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#view");
        Operand::Copy(self.proxy_hot_place(u, pty, i))
    }

    /// The address of the `any` table of type `ty`.
    fn any_table_of(&mut self, ty: TyId) -> Option<Operand> {
        let imp = self.cx.hir.any_impl()?;
        Some(self.vtable_addr(super::glue::VtableKey::Impl(imp, ty)))
    }
}
