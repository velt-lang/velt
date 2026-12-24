//! `AnyTo` of an `any` holding a `Record<string, any>` to an object type: the object built from
//! the record's entries (`{} as Pick<T, K>`, docs/internals/design/deferred-types.md "Values of
//! deferred types in a generic body").

use velt_sema::hir::{self, DynMemberKind, TyId, TyKind};

use super::any_glue::OBJECT_PROTO;
use super::any_member::{SLOT_APPLY, ST_OK, ST_UNSUPPORTED};
use super::any_ready::Ready;
use super::glue::{Glue, VtableKey};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// How deep an object's members are filled from a record's or object's members, one inside
/// another (`{ inner: { deep: { f } } }`): a type that contains itself ends there.
pub(super) const FILL_DEPTH: u32 = 4;

impl FnLower<'_, '_> {
    /// The `Record<string, any>` type, if the program has the prelude's `Record`.
    pub(super) fn record_of_any(&mut self) -> Option<TyId> {
        let d = (0..self.cx.hir.all_defs().len() as u32)
            .map(hir::DefId)
            .find(|&d| {
                matches!(self.cx.hir.def(d), hir::Def::Adt(a)
                if (a.name == "Record" || a.name.ends_with("::Record"))
                    && a.fields.first().is_some_and(|f| f.name == "entries"))
            })?;
        let (str_ty, any) = (self.cx.str_ty(), self.cx.any_ty());
        Some(self.cx.intern(TyKind::Adt(d, vec![str_ty, any])))
    }

    /// Where the `any` at `p` (of type `from`, owned) holds a `Record<string, any>` and `ty` is
    /// an object type without optional fields: `ty` built from the record's entries, each value
    /// converted as `AnyTo` converts it, a missing key a `TypeError` naming it
    /// (docs/internals/design/deferred-types.md "Values of deferred types in a generic body");
    /// then on to `done` with it in `out`. Any other value goes on in the current block. Nothing
    /// for other target types.
    pub(super) fn any_record_fill(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: crate::vir::BlockId,
    ) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let hir::Def::Adt(a) = self.cx.hir.def(d) else {
            return;
        };
        if !self.cx.hir.record_fills()
            || self.record_fill >= FILL_DEPTH
            || self.cx.is_class(ty)
            || a.fields.is_empty()
        {
            return;
        }
        let names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
        let optional: Vec<bool> = a.fields.iter().map(|f| f.optional || f.cell).collect();
        if a.name == "Record" || a.name.ends_with("::Record") {
            return;
        }
        let Some(rec) = self.record_of_any() else {
            return;
        };
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let want = self.vtable_addr(VtableKey::Impl(imp, rec));
        let is_rec = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
        let (fill, no) = (self.new_block(), self.new_block());
        self.branch(is_rec, fill, no);
        self.switch_to(fill);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let tys = self.cx.adt_field_tys(ty);
        let filling = self.record_fill;
        self.record_fill += 1;
        // The value is a record here, never a proxy: its reads route no trap's error (a
        // conversion that throws nothing, proxy_throws.rs).
        let routes = std::mem::replace(&mut self.proxy_routes, false);
        let mut ops = vec![];
        let mut flags = vec![];
        // Whether the record has each field's key (`record_fill_order`).
        let mut present = vec![];
        for (i, (name, fty)) in names.iter().zip(tys).enumerate() {
            let tmp = Place::local(self.temp(avt));
            let symbol = self.record_fill_symbol(&data, rec, name, &tmp);
            let is_symbol = symbol.is_some();
            // Whether the record has the key (a key set to `undefined` is present).
            let has = symbol.unwrap_or_else(|| {
                let ta = self.addr(tmp.clone());
                let key = self.str_lit(name);
                let ka = self.operand_addr(key, Ty::Agg(crate::vir::STR_AGG));
                self.any_get_str(&data, &desc, ka.clone(), ta);
                self.cx.note_any_has();
                let st = self.any_slot(
                    desc.clone(),
                    super::any_has::SLOT_HAS,
                    vec![data.clone(), ka, cint(0, Ty::Ptr)],
                    vec![Ty::Ptr; 3],
                );
                let yes = cint(super::any_has::HAS_YES, Ty::U8);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, st, yes))
            });
            let (absent, ok) = (self.new_block(), self.new_block());
            self.branch(has, ok, absent);
            if !optional[i] {
                // A key `{} as D` never set: TypeScript would hand out an object without it.
                self.switch_to(absent);
                self.panic_msg(&format!(
                    "TypeError: an object built with `{{}} as` a type lacks its field `{name}`"
                ));
                self.terminate(crate::vir::Terminator::Unreachable);
                self.switch_to(ok);
                let v = self.any_unbox_member(&tmp, fty);
                if !self.cx.is_unit(fty) {
                    ops.push(v);
                }
                present.push(Operand::Const(Const::Bool(!is_symbol), Ty::Bool));
                continue;
            }
            // An optional field: absent while the record lacks the key, else its value.
            let vt = self.cx.ty(fty);
            let (val, flag) = (
                Place::local(self.temp(vt)),
                Place::local(self.temp(Ty::Bool)),
            );
            let join = self.new_block();
            self.switch_to(absent);
            self.drop_glue(tmp.clone(), any);
            // An absent `a?: any` holds the dynamic `undefined`, any other the option's nothing.
            let none = match self.cx.hir.any_impl().filter(|_| self.cx.is_dynamic(fty)) {
                Some(imp) => self.dynamic_undefined_moved(imp, fty),
                None => self.none_value(fty),
            };
            self.assign(val.clone(), Rvalue::Use(none));
            self.assign(
                flag.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
            );
            self.goto(join);
            self.switch_to(ok);
            let v = match self.cx.cell_field(ty, i as u32) {
                // Held out of line: a new cell holding the value.
                Some((cell, value)) => {
                    let inner = self.any_unbox_member(&tmp, value);
                    let obj = self.alloc_object_raw(cell);
                    let fp = self.field_place(&obj, cell, 0);
                    self.store(fp, inner);
                    Operand::Copy(obj)
                }
                None => self.any_unbox_member(&tmp, fty),
            };
            self.assign(val.clone(), Rvalue::Use(v));
            self.assign(
                flag.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool)),
            );
            self.goto(join);
            self.switch_to(join);
            if !self.cx.is_unit(fty) {
                ops.push(Operand::Copy(val));
            }
            // A symbol key is not among the keys whose order is compared.
            present.push(match is_symbol {
                true => Operand::Const(Const::Bool(false), Ty::Bool),
                false => Operand::Copy(flag.clone()),
            });
            if self.cx.presence_slot(ty, i as u32).is_some() {
                flags.push(Operand::Copy(flag));
            }
        }
        self.record_fill = filling;
        self.proxy_routes = routes;
        let word = self.record_fill_order(&data, (rec, ty), &names, &present);
        ops.extend(flags);
        ops.extend(word);
        // The record's keys `ty` lacks, and the order it set them in, when `ty` keeps them
        // (extra_keys.rs).
        let known = self.known_source(&desc, ty, &names);
        match self.fill_extras((p, from), ty, known.as_ref()) {
            Some(e) => ops.push(e),
            None => self.drop_glue(p.clone(), from),
        }
        let v = self.filled_object(ty, ops);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }

    /// Where a symbol constant names the field `name`: the value the record `data` (of type `rec`)
    /// has at that symbol into `out` (`undefined` without it), and whether it has one. A record
    /// keeps its symbol keys in a table of their own, which the name doesn't find.
    fn record_fill_symbol(
        &mut self,
        data: &Operand,
        rec: TyId,
        name: &str,
        out: &Place,
    ) -> Option<Operand> {
        if !name.starts_with('\u{FFFF}') {
            return None;
        }
        let hir = self.cx.hir;
        let &(_, constant) = (hir.symbol_members().all().iter()).find(|(n, _)| n == name)?;
        let hook =
            &velt_common::std_hooks::HOOKS[velt_common::std_hooks::hook_index::record_symbol_get];
        self.cx.std_hook_if_loaded(&hook.qualified())?;
        let (_, v) = self.prelude_record(rec)?;
        let symbol_ty = self.cx.intern(TyKind::Symbol);
        let symbol = self.expr(&hir::Expr {
            kind: hir::ExprKind::Global(constant),
            ty: symbol_ty,
            span: Default::default(),
        });
        let data = self.copy_to_temp(data.clone(), Ty::Ptr);
        let this = self.any_this(data, rec);
        let (r, s) = (
            ty::Record::arg(this.clone()),
            ty::Symbol::arg(symbol.clone()),
        );
        hooks::record_symbol_get(self, [v], r, s).emit_to(self, out.clone());
        let (r, s) = (ty::Record::arg(this), ty::Symbol::arg(symbol));
        Some(hooks::record_symbol_in(self, [v], r, s).emit(self).op())
    }

    /// Checks the keys of the record `data` holds (of type `rec`, `[RECORD_KEY_NAMES]` in
    /// JavaScript's order) against the object type `ty` with fields `names`, the record holding
    /// those `present`, and gives the word of `ty`'s objects when they carry their own order.
    /// A key `ty` lacks is a `TypeError` (docs/internals/design/deferred-types.md "Values of
    /// deferred types in a generic body"). When `ty`'s objects carry their own order (its
    /// literals disagree on it, velt_sema `key_order`), the object takes the record's order, as
    /// Node's object keeps the order the keys were set in, and the fields the record lacks come
    /// after them in declaration order. Otherwise the object lists its keys in its type's order,
    /// so the record's keys must come in declaration order or in that listing order, and keys
    /// in another order are a `TypeError` too.
    fn record_fill_order(
        &mut self,
        data: &Operand,
        (rec, ty): (TyId, TyId),
        names: &[String],
        present: &[Operand],
    ) -> Option<Operand> {
        let key_names = self.plain_adt(rec).and_then(|(d, _)| {
            self.dyn_members_of(d).into_iter().find(|m| {
                m.name == velt_common::std_key!(record_key_names) && m.kind == DynMemberKind::Method
            })
        });
        let Some(r) = key_names.and_then(|m| self.ready(rec, &m)) else {
            return self.order_operand(ty, None);
        };
        // An object that keeps the keys its type lacks keeps the order they were set in too
        // (extra_keys.rs): no key and no order is refused.
        let extras = self.cx.extras_slot(ty).is_some();
        if extras && self.cx.order_slot(ty).is_none() {
            return None;
        }
        let dl = self.temp(Ty::Ptr);
        self.assign(Place::local(dl), Rvalue::Use(data.clone()));
        let this = self.any_this(dl, rec);
        let keys_v = self.invoke_ready(&r, this, vec![]);
        let keys_ty = r.ret;
        let kt = self.cx.ty(keys_ty);
        let keys = Place::local(self.temp(kt));
        self.assign(keys.clone(), Rvalue::Use(keys_v));
        // A program that shares `string[]`s boxes them (`Cx::boxed`).
        let arr = self.content(&keys, keys_ty);
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(&arr, Proj::Field(1)))),
        );
        let bad = self.new_block();
        let word = match self.cx.order_slot(ty) {
            Some(_) => Some(self.record_keys_word(&arr, len, names, (bad, extras))),
            None => {
                // The type's listing order, when it is not the declaration's (key_order.rs).
                let listed = self.plain_adt(ty).and_then(|(d, _)| self.cx.key_order(d));
                let listed = listed.filter(|o| {
                    o.len() == names.len()
                        && o.iter().all(|&i| (i as usize) < names.len())
                        && o.iter().enumerate().any(|(j, &i)| i as usize != j)
                });
                let declared: Vec<u32> = (0..names.len() as u32).collect();
                let other = match listed {
                    Some(_) => self.new_block(),
                    None => bad,
                };
                self.record_keys_in(&arr, len.clone(), (names, present), &declared, other);
                if let Some(listed) = listed {
                    let ok = self.new_block();
                    self.goto(ok);
                    self.switch_to(other);
                    self.record_keys_in(&arr, len, (names, present), &listed, bad);
                    self.goto(ok);
                    self.switch_to(ok);
                }
                None
            }
        };
        let ok = self.new_block();
        self.goto(ok);
        self.switch_to(bad);
        self.panic_msg(
            "TypeError: an object built with `{} as` a type has its keys in another order than the type's fields, or keys the type lacks",
        );
        self.terminate(crate::vir::Terminator::Unreachable);
        self.switch_to(ok);
        self.drop_glue(keys, keys_ty);
        word
    }

    /// The keys `arr` (`len` of them) are the names of the fields the record holds (`present`),
    /// in the order `order` gives (field indices); else to `bad`.
    fn record_keys_in(
        &mut self,
        arr: &Place,
        len: Operand,
        (names, present): (&[String], &[Operand]),
        order: &[u32],
        bad: crate::vir::BlockId,
    ) {
        let str_ = self.cx.str_ty();
        let j = Place::local(self.temp(Ty::U64));
        self.assign(j.clone(), Rvalue::Use(cint(0, Ty::U64)));
        for &i in order {
            let (name, has) = (&names[i as usize], &present[i as usize]);
            let (check, next) = (self.new_block(), self.new_block());
            self.branch(has.clone(), check, next);
            self.switch_to(check);
            let jv = Operand::Copy(j.clone());
            let more =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, jv.clone(), len.clone()));
            let at = self.new_block();
            self.branch(more, at, bad);
            self.switch_to(at);
            let key = self.elem_place(arr, jv.clone(), str_);
            let same = self.record_key_is(key, name);
            let step = self.new_block();
            self.branch(same, step, bad);
            self.switch_to(step);
            let j1 = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, jv, cint(1, Ty::U64)));
            self.assign(j.clone(), Rvalue::Use(j1));
            self.goto(next);
            self.switch_to(next);
        }
        let all = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, Operand::Copy(j), len));
        let ok = self.new_block();
        self.branch(all, ok, bad);
        self.switch_to(ok);
    }

    /// The key order word of an object of fields `names` whose keys are set in the order of
    /// `arr` (`len` keys, each the name of a field, else to `bad`), then the fields it lacks in
    /// declaration order (key_order_word.rs).
    fn record_keys_word(
        &mut self,
        arr: &Place,
        len: Operand,
        names: &[String],
        (bad, extras): (crate::vir::BlockId, bool),
    ) -> Operand {
        let str_ = self.cx.str_ty();
        // `out` gathers nibbles from bit 4 on, `at` is the next one's shift, `seen` the fields
        // placed.
        let (out, at, seen) = (self.temp(Ty::U64), self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(at), Rvalue::Use(cint(4, Ty::U64)));
        self.assign(Place::local(seen), Rvalue::Use(cint(0, Ty::U64)));
        let j = self.temp(Ty::U64);
        self.assign(Place::local(j), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(j, len, |lw, jv| {
            let key = lw.elem_place(arr, jv, str_);
            let next = lw.new_block();
            for (i, name) in names.iter().enumerate() {
                let same = lw.record_key_is(key.clone(), name);
                let (hit, miss) = (lw.new_block(), lw.new_block());
                lw.branch(same, hit, miss);
                lw.switch_to(hit);
                lw.or_nibble(out, at, cint(i as i128, Ty::U64));
                let sv = Operand::Copy(Place::local(seen));
                let bit = cint(1i128 << i, Ty::U64);
                let s = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, sv, bit));
                lw.assign(Place::local(seen), Rvalue::Use(s));
                lw.goto(next);
                lw.switch_to(miss);
            }
            // A key the type lacks: kept with the extra keys when the type keeps them.
            lw.goto(if extras { next } else { bad });
            lw.switch_to(next);
        });
        for i in 0..names.len() {
            let sv = Operand::Copy(Place::local(seen));
            let m = self.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::BitAnd, sv, cint(1i128 << i, Ty::U64)),
            );
            let missing =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, m, cint(0, Ty::U64)));
            let (add, next) = (self.new_block(), self.new_block());
            self.branch(missing, add, next);
            self.switch_to(add);
            self.or_nibble(out, at, cint(i as i128, Ty::U64));
            self.goto(next);
            self.switch_to(next);
        }
        let n = cint(names.len() as i128, Ty::U64);
        let o = Operand::Copy(Place::local(out));
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, o, n))
    }

    /// Is the string at `key` `name`?
    fn record_key_is(&mut self, key: Place, name: &str) -> Operand {
        let lit = self.str_lit(name);
        let (ka, la) = (
            self.addr(key),
            self.operand_addr(lit, Ty::Agg(crate::vir::STR_AGG)),
        );
        self.str_eq(ka, la)
    }
}

impl FnLower<'_, '_> {
    /// `r[key]` on a `Record<string, V>`: its `[RECORD_GET]` (a missing key is `undefined`, but for
    /// `Object.prototype`'s names, which come later).
    pub(super) fn any_get_record(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        out: &Place,
        ty: TyId,
    ) {
        let Some(r) = self.record_get_ready(ty) else {
            return self.ret_status(ST_UNSUPPORTED);
        };
        let (named, other) = (self.new_block(), self.new_block());
        self.when_named(key, named, other);
        self.switch_to(named);
        let mut args = [data, key].map(|l| Operand::Copy(Place::local(l))).to_vec();
        args.push(self.addr(out.clone()));
        let st = self.direct_glue(Glue::AnyGetNamed, ty, args);
        self.terminate(Terminator::Return(st));
        self.switch_to(other);
        if let Some((v, plain)) = self.record_defined(data, ty) {
            let this = ty::Record::arg(self.any_this(data, ty));
            let k = ty::Str::arg(Operand::Copy(Place::local(key)));
            hooks::record_defined_get(self, [v], this, k).emit_to(self, out.clone());
            self.ret_status(ST_OK);
            self.switch_to(plain);
        }
        self.record_get_into(&r, (data, key), out, ty);
        self.ret_status(ST_OK);
    }

    /// The body of `Glue::AnyGetNamed` for the record type `ty`.
    pub(super) fn any_get_named_body(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        out: vir::Local,
        ty: TyId,
    ) {
        self.push_scope(super::ScopeKind::Block);
        let (inherited, own) = (self.new_block(), self.new_block());
        self.when_inherited((data, key), ty, inherited, own);
        self.switch_to(inherited);
        self.ret_status(ST_UNSUPPORTED);
        self.switch_to(own);
        if let Some((_, v)) = self.prelude_record(ty) {
            let this = ty::Record::arg(self.any_this(data, ty));
            let k = ty::Str::arg(Operand::Copy(Place::local(key)));
            let out = self.any_out(out);
            hooks::record_own_get(self, [v], this, k).emit_to(self, out);
        }
        self.ret_status(ST_OK);
        self.scopes.pop();
    }

    /// Goes to `named` where the string `key` is one of `Object.prototype`'s names, else to `other`.
    fn when_named(&mut self, key: vir::Local, named: vir::BlockId, other: vir::BlockId) {
        for name in OBJECT_PROTO {
            let next = self.on_key(key, name);
            self.goto(named);
            self.switch_to(next);
        }
        self.goto(other);
    }

    /// Goes to `inherited` where the string `key`, one of `Object.prototype`'s names, is a member the
    /// record at `data` inherits, and to `own` where the record has the key itself, which is one like
    /// any other (`JSON.parse('{"constructor":1}')`, #6516), or inherits none
    /// (`Object.create(null)`).
    fn when_inherited(
        &mut self,
        (data, key): (vir::Local, vir::Local),
        ty: TyId,
        inherited: vir::BlockId,
        own: vir::BlockId,
    ) {
        match self.prelude_record(ty) {
            Some((k, v)) if matches!(self.cx.kind(k), TyKind::Str) => {
                let this = ty::Record::arg(self.any_this(data, ty));
                let k = ty::Str::arg(Operand::Copy(Place::local(key)));
                let inherits = hooks::record_inherits(self, [v], this, k).emit(self).op();
                self.branch(inherits, inherited, own);
            }
            _ => self.goto(inherited),
        }
    }

    /// In a program that can define properties on records (std/lang/record/defined_any.velt is
    /// loaded, #6004), a string key read, written or deleted through `any` on the record of
    /// type `ty` at `data` may name one. Continues where the record has some, with the type of its
    /// values, for that module's hooks; the block given is for a record without any, which goes on
    /// as in every other program. `None`: no such program.
    pub(super) fn record_defined(
        &mut self,
        data: vir::Local,
        ty: TyId,
    ) -> Option<(TyId, vir::BlockId)> {
        let hook =
            &velt_common::std_hooks::HOOKS[velt_common::std_hooks::hook_index::record_defined_get];
        self.cx.std_hook_if_loaded(&hook.qualified())?;
        let (k, v) = self.prelude_record(ty)?;
        if !matches!(self.cx.kind(k), TyKind::Str) {
            return None;
        }
        let this = ty::Record::arg(self.any_this(data, ty));
        let some = hooks::record_defines(self, [v], this).emit(self).op();
        let (yes, plain) = (self.new_block(), self.new_block());
        self.branch(some, yes, plain);
        self.switch_to(yes);
        Some((v, plain))
    }

    /// The record type `ty`'s `[RECORD_GET]`, ready to call from glue, when its keys are strings.
    fn record_get_ready(&mut self, ty: TyId) -> Option<Ready> {
        let (k, _) = self
            .prelude_record(ty)
            .unwrap_or_else(|| super::ice("record"));
        let get = self.plain_adt(ty).and_then(|(d, _)| {
            self.dyn_members_of(d).into_iter().find(|m| {
                m.name == velt_common::std_key!(record_get) && m.kind == DynMemberKind::Method
            })
        });
        let ready = get.and_then(|m| self.ready(ty, &m));
        ready.filter(|_| matches!(self.cx.kind(k), TyKind::Str))
    }

    /// The value the record (`data`, of type `ty`) holds at the string `key`, boxed into `out`
    /// (`undefined` for a key it lacks), read with its `[RECORD_GET]` `r`.
    fn record_get_into(
        &mut self,
        r: &Ready,
        (data, key): (vir::Local, vir::Local),
        out: &Place,
        ty: TyId,
    ) {
        let (k, _) = self
            .prelude_record(ty)
            .unwrap_or_else(|| super::ice("record"));
        let kvt = self.cx.ty(k);
        let kp = self.deref_param(key, k);
        let ks = self.share_value(Operand::Copy(kp), k);
        let kslot = Place::local(self.copy_to_temp(ks, kvt));
        let this = self.any_this(data, ty);
        self.any_invoke(r, this, vec![(kslot, k)], out);
    }

    /// `rec.k(args)` on a record with string keys held by an `any` (`Object.create(null)`
    /// with functions stored into it): the value at `k` called through its own apply slot, as
    /// a field of type `any` is (`any_call_body`), with the record as `this` for a function
    /// that uses it. A key the record lacks is `undefined`, so the call is "not a function".
    /// The slot owns the arguments and writes `*out`.
    pub(super) fn any_record_value_call(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let Some(r) = self.record_get_ready(ty) else {
            self.any_drop_args(argv, 0, argc);
            return self.ret_status(ST_UNSUPPORTED);
        };
        // The members every object has (later): one shared exit for all of them.
        let unsupported = self.new_block();
        let own = self.new_block();
        let named = self.new_block();
        self.when_named(key, named, own);
        self.switch_to(named);
        self.when_inherited((data, key), ty, unsupported, own);
        self.switch_to(own);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let held = Place::local(self.temp(avt));
        let defined = self.record_defined(data, ty);
        let read = defined.map(|(v, plain)| {
            let this = ty::Record::arg(self.any_this(data, ty));
            let k = ty::Str::arg(Operand::Copy(Place::local(key)));
            hooks::record_defined_get(self, [v], this, k).emit_to(self, held.clone());
            let read = self.new_block();
            self.goto(read);
            self.switch_to(plain);
            read
        });
        self.record_get_into(&r, (data, key), &held, ty);
        if let Some(read) = read {
            self.goto(read);
            self.switch_to(read);
        }
        let (fd, fdesc) = self.any_parts(Operand::Copy(held.clone()), any);
        self.this_fn_method_call((&held, any, &fd, &fdesc), (data, argv, argc, out), ty);
        let a = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let a = vec![fd, a[0].clone(), a[1].clone(), a[2].clone()];
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(fdesc, SLOT_APPLY, a, p);
        self.drop_glue(held, any);
        self.terminate(Terminator::Return(st));
        self.switch_to(unsupported);
        self.any_drop_args(argv, 0, argc);
        self.ret_status(ST_UNSUPPORTED);
    }
}
