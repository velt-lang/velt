//! `Object.keys(x)` on an `any`, `object` or `Function` (`Intrinsic::AnyKeys`; issue #924,
//! hir_encodings.md "any and unknown"): one indirect call through slot 13 of the descriptor,
//! `AnyKeys (data, out: *string[]) -> u8`, present only when the program lists keys that way
//! (`Boxing::any_keys`). The slot writes the own enumerable string keys of the value held to
//! `*out` in JavaScript's order and answers `ST_OK`, or answers `ST_UNSUPPORTED` (a
//! `TypeError`, nothing written):
//!
//! - struct, class and object types: their fields (array-index names first, ascending; an
//!   optional field of a struct or object type only while present; no `#` or symbol fields;
//!   none a standard library base class declares); a class object seen through a base class's
//!   table is handed to its own class's glue;
//! - a `Record<string, V>`: its `[RECORD_KEY_NAMES]()` (insertion order);
//! - arrays, tuples and strings: their indexes as strings; a typed array (or a program's subclass
//!   of one): its indices up to its std class's `length`, then the subclass's own fields
//!   (any_reflect_typed.rs);
//! - booleans, numbers, symbols, functions, promises and the standard library's classes (a
//!   `Map`, a `Set`, an `Error`): none;
//! - a proxy: `Proxy[PROXY_KEYS]()` (std/lang/proxy/index.velt), which runs its `ownKeys` and
//!   `getOwnPropertyDescriptor` traps;
//! - `JsonValue`: not yet.

use velt_sema::hir::{self, DynMemberKind, TyId, TyKind};

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

pub(super) const SLOT_KEYS: i128 = 13;

impl FnLower<'_, '_> {
    /// `AnyKeys`: `Object.keys(o)`, an owned `string[]`.
    pub(super) fn any_keys(&mut self, o: &hir::Expr, ty: TyId) -> Operand {
        self.cx.note_any_keys();
        let sa = self.sub(ty);
        let (data, desc) = self.any_receiver(o);
        if self.dead() {
            return super::unit();
        }
        // Node's `TypeError: Cannot convert undefined or null to object`.
        let tag = self.any_tag_of(desc.clone());
        let one = cint(TAG_NULL as i128, Ty::U64);
        let nil = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag, one));
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(nil, bad, ok);
        self.switch_to(bad);
        self.panic_msg("TypeError: Cannot convert undefined or null to object");
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
        let vt = self.cx.ty(sa);
        let out = self.temp(vt);
        let done = self.proxy_branch(
            velt_common::std_key!(proxy_keys),
            &data,
            &desc,
            |lw, obj, pty, r| {
                let v = lw.proxy_keys_direct((obj, pty, r));
                lw.assign(Place::local(out), Rvalue::Use(v));
            },
        );
        let oa = self.addr(Place::local(out));
        let st = self.any_slot(desc, SLOT_KEYS, vec![data, oa], vec![Ty::Ptr; 2]);
        let unsupported = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st, cint(ST_UNSUPPORTED, Ty::U8)),
        );
        let (no, yes) = (self.new_block(), self.new_block());
        self.branch(unsupported, no, yes);
        self.switch_to(no);
        self.panic_msg(
            "TypeError: `Object.keys` through `any` is not supported for this value yet (#924)",
        );
        self.terminate(Terminator::Unreachable);
        self.switch_to(yes);
        self.proxy_join(done);
        self.owned_result(Some(out), sa)
    }

    /// The body of the keys slot (module docs) for `ty`.
    pub(super) fn any_keys_glue(&mut self, data: vir::Local, out: vir::Local, ty: TyId) {
        self.push_scope(super::ScopeKind::Block);
        self.any_keys_body(data, out, ty);
        self.scopes.pop();
    }

    fn any_keys_body(&mut self, data: vir::Local, out: vir::Local, ty: TyId) {
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let outp = Place {
            local: out,
            proj: [Proj::Deref(self.cx.ty(sa))].into(),
        };
        if self.is_proxy(ty) {
            // Its `ownKeys` and `getOwnPropertyDescriptor` traps (`Proxy[PROXY_KEYS]`), whose
            // `string[]` goes to `*out` as it is (never boxed: a `string[]` an `any` held
            // would be a counted type in every program that loads `Proxy`).
            let Some(v) = self.proxy_invoke_typed(velt_common::std_key!(proxy_keys), data, ty)
            else {
                return self.ret_status(ST_UNSUPPORTED);
            };
            self.store(outp, v);
            return self.ret_status(ST_OK);
        }
        if self.cx.is_json_value(ty) {
            return self.ret_status(ST_UNSUPPORTED);
        }
        if self.prelude_record(ty).is_some() {
            return self.any_keys_record(data, &outp, ty);
        }
        if self.fn_props(ty) {
            self.fn_prop_keys(data, &outp, ty);
            return self.ret_status(ST_OK);
        }
        if let Some(names) = self.class_static_names(data, ty) {
            self.store(outp, names);
            return self.ret_status(ST_OK);
        }
        if let Some((d, _)) = self.plain_adt(ty) {
            self.any_subclass_dispatch(Glue::AnyKeys, ty, d, &[data, out]);
            return self.any_keys_fields(data, &outp, ty, d);
        }
        match self.cx.kind(ty) {
            TyKind::Array(_) | TyKind::Str => {
                let vp = self.any_value_place(data, ty);
                let n = match self.cx.kind(ty) {
                    TyKind::Str => self.str_len(Operand::Copy(vp)),
                    _ => {
                        let arr = self.content(&vp, ty);
                        Operand::Copy(proj(&arr, Proj::Field(1)))
                    }
                };
                let n = self.rvalue_temp(Ty::U64, Rvalue::Cast(n, Ty::U64));
                self.index_keys_into(&outp, n);
            }
            TyKind::Tuple(es) => self.index_keys_into(&outp, cint(es.len() as i128, Ty::U64)),
            TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Symbol
            | TyKind::Map(..)
            | TyKind::Promise(..)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_) => {
                let v = self.array_lit(&[], sa);
                self.store(outp, v);
            }
            _ => return self.ret_status(ST_UNSUPPORTED),
        }
        self.ret_status(ST_OK);
    }

    /// `["0", "1", …]` up to the `u64` `n`, written to the `string[]` place `out`.
    fn index_keys_into(&mut self, out: &Place, n: Operand) {
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let v = self.array_lit(&[], sa);
        let svt = self.cx.ty(sa);
        let ap = Place::local(self.copy_to_temp(v, svt));
        let arr = self.content(&ap, sa);
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, n, |lw, kv| {
            let s = lw.temp(Ty::Agg(STR_AGG));
            hooks::uint_text(lw, Construct::Dynamic, ty::U64::arg(kv)).emit_to(lw, Place::local(s));
            lw.push_value(&arr, str_, Operand::Copy(Place::local(s)));
        });
        self.store(out.clone(), Operand::Copy(ap));
    }

    /// The keys of a struct, class or object value (module docs), written to `out`.
    fn any_keys_fields(&mut self, data: vir::Local, out: &Place, ty: TyId, d: hir::DefId) {
        let a = self.cx.adt_def(d);
        let (std, all) = (
            a.name
                .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
                && a.kind != hir::AdtKind::Anon,
            a.fields.len(),
        );
        // Fields a standard library base class declares (an `Error`'s) are not the object's
        // own enumerable ones; a standard library class has none.
        let std_prefix = if std { all } else { self.std_base_fields(d) };
        let vp = self.any_value_place(data, ty);
        let ap = match self.cx.error_keys(d) {
            Some(keys) if self.cx.class_word_index(ty).is_none() => {
                self.error_field_keys(&vp, ty, d, &keys)
            }
            _ => self.field_keys(Some(data), &vp, ty, d, std_prefix),
        };
        // Those its type lacks too, when it keeps them (extra_keys.rs).
        self.extras_list(&vp, ty, &ap, false);
        self.store(out.clone(), Operand::Copy(ap));
        self.ret_status(ST_OK);
    }

    /// `KeysInOrder`: `Object.keys(x)` of the struct or object type `d`; `names` its keys in
    /// declaration order, which this is unless the program's literals write them in another
    /// (key_order.rs), or the object has others its type lacks (extra_keys.rs).
    pub(super) fn keys_in_order(
        &mut self,
        d: hir::DefId,
        x: &hir::Expr,
        names: &hir::Expr,
    ) -> Operand {
        // The type as lowering sees it: a field-only interface's object type is its twin
        // (velt_sema `readonly`), whose fields `x` holds, and an instance of a generic object
        // type the definition of its shape.
        let ty = self.sub(x.ty);
        let d = match self.cx.kind(ty) {
            TyKind::Adt(t, _) => t,
            _ => d,
        };
        if self.cx.extras_slot(ty).is_none() {
            return self.type_keys(d, x, names);
        }
        let xp = self.place_expr(x);
        let Some(has) = self.has_extras(&xp, ty).filter(|_| !self.dead()) else {
            return super::unit();
        };
        let vt = self.cx.ty(names.ty);
        let out = Place::local(self.temp(vt));
        let (all, own, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, all, own);
        self.switch_to(all);
        // `extras_list` drops what the list is made of, as in glue: the scope has no drops to emit.
        self.push_scope(super::ScopeKind::Block);
        let keys = self.field_keys(None, &xp, ty, d, 0);
        self.extras_list(&xp, ty, &keys, false);
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(keys)));
        self.scopes.pop();
        self.goto(done);
        self.switch_to(own);
        // What the names are made of is dropped here: it is nothing on the other path.
        self.push_scope(super::ScopeKind::Block);
        let keys = self.type_keys(d, x, names);
        let keys = match &keys {
            Operand::Copy(p) if !self.take_temp(p) => self.share_value(keys, names.ty),
            _ => keys,
        };
        self.assign(out.clone(), Rvalue::Use(keys));
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
        self.own_temp(out.local, names.ty);
        Operand::Copy(out)
    }

    /// [`Self::keys_in_order`] of an object with its type's keys alone.
    fn type_keys(&mut self, d: hir::DefId, x: &hir::Expr, names: &hir::Expr) -> Operand {
        let ty = self.sub(x.ty);
        if self.listed_keys(d, 0).len() < 2 {
            return self.expr(names);
        }
        // Each object's own order: its word (key_order_word.rs).
        let own = self.cx.per_object(d);
        if self.cx.key_order(d).is_none() && !own {
            return self.expr(names);
        }
        // Every key always present: one list per type, the constant `names` reordered.
        if let Some(names) = (!own).then(|| self.reordered_names(d, names)).flatten() {
            return self.expr(&names);
        }
        let xp = self.place_expr(x);
        if self.dead() {
            return super::unit();
        }
        Operand::Copy(self.field_keys(None, &xp, ty, d, 0))
    }

    /// `names` (an array literal of `d`'s keys in declaration order) in the order `d`'s keys are
    /// listed, when none of them may be absent: the same constant array main builds, reordered.
    /// `None` when a key is optional or a cell, or `names` is not the literal of those keys.
    fn reordered_names(&mut self, d: hir::DefId, names: &hir::Expr) -> Option<hir::Expr> {
        let hir::ExprKind::ArrayLit(lits) = &names.kind else {
            return None;
        };
        let keys = self.listed_keys(d, 0);
        if keys.iter().any(|&(_, _, optional)| optional) {
            return None;
        }
        let text = |e: &hir::Expr| match &e.kind {
            hir::ExprKind::Lit(hir::Lit::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let mut left: Vec<Option<&hir::Expr>> = lits.iter().map(Some).collect();
        let mut out = Vec::with_capacity(lits.len());
        for (name, _, _) in &keys {
            let at =
                (left.iter()).position(|l| l.is_some_and(|e| text(e).as_ref() == Some(name)))?;
            out.push(left[at].take()?.clone());
        }
        left.iter().all(Option::is_none).then(|| hir::Expr {
            kind: hir::ExprKind::ArrayLit(out),
            ..names.clone()
        })
    }

    /// The keys of type `d` from field `std_prefix` on, in the order they are listed (module
    /// docs; key_order.rs), hidden ones left out: (name, field index after `std_prefix`, may be
    /// absent).
    fn listed_keys(&mut self, d: hir::DefId, std_prefix: usize) -> Vec<(String, usize, bool)> {
        let a = self.cx.adt_def(d);
        let class = a.kind == hir::AdtKind::Class;
        let fields: Vec<(String, bool)> = a.fields[std_prefix..]
            .iter()
            .map(|f| {
                (
                    f.name.clone(),
                    ((f.optional || f.cell) && !class) || f.declared_only,
                )
            })
            .collect();
        // An object literal's accessor fields list the property each stands for, once (a
        // setter next to its getter is no key of its own: `#` hides it, as a private field).
        let fields: Vec<(String, bool)> = (fields.into_iter())
            .map(|(n, o)| match self.field_prop(d, &n) {
                Some(p) => (p, o),
                None => (format!("#{n}"), o),
            })
            .collect();
        // The order the program's literals add the keys in, when it is not the declaration's.
        let added: Vec<usize> = match self.cx.key_order(d) {
            Some(o) if std_prefix == 0 => o.iter().map(|&i| i as usize).collect(),
            _ => (0..fields.len()).collect(),
        };
        let names: Vec<&str> = added.iter().map(|&i| fields[i].0.as_str()).collect();
        let order = velt_sema::property_order::js_key_order(&names);
        (order.into_iter().map(|k| added[k]))
            .filter(|&i| !velt_sema::property_order::is_hidden_key(&fields[i].0))
            .map(|i| (fields[i].0.clone(), i, fields[i].1))
            .collect()
    }

    /// The keys of the value at `vp` of type `ty` (def `d`) from field `std_prefix` on, in the
    /// order they are listed ([`Self::listed_keys`]): a new `string[]`.
    pub(super) fn field_keys(
        &mut self,
        data: Option<vir::Local>,
        vp: &Place,
        ty: TyId,
        d: hir::DefId,
        std_prefix: usize,
    ) -> Place {
        let keys = self.listed_keys(d, std_prefix);
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        // An object with its own key order writes its keys in a loop: room for all of them, and
        // for the one store past them that its string keys' loop may make (key_order_names.rs).
        let v = match self.cx.order_slot(ty) {
            Some(_) if !keys.is_empty() => {
                self.with_capacity(cint(keys.len() as i128 + 1, Ty::U64), sa)
            }
            _ => self.array_lit(&[], sa),
        };
        let svt = self.cx.ty(sa);
        let ap = Place::local(self.copy_to_temp(v, svt));
        let arr = self.content(&ap, sa);
        // A typed array's indices come first, as Node's own keys: up to its std class's
        // `length` (any_reflect_typed.rs), whatever a subclass's own getter says.
        if let (Some(data), true) = (data, self.reflect_typed_array(d)) {
            let std = self.reflect_typed_std(d);
            let n = self.reflect_typed_len(data, ty, std);
            let k = self.temp(Ty::U64);
            self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
            self.count_loop(k, n, |lw, kv| {
                let s = lw.temp(Ty::Agg(STR_AGG));
                hooks::uint_text(lw, Construct::Dynamic, ty::U64::arg(kv))
                    .emit_to(lw, Place::local(s));
                lw.push_value(&arr, str_, Operand::Copy(Place::local(s)));
            });
        }
        let items: Vec<(u32, String, bool)> = (keys.into_iter())
            .map(|(name, i, optional)| ((std_prefix + i) as u32, name, optional))
            .collect();
        // In the object's own order when its type's is each object's own (key_order_word.rs):
        // its string keys from a table, in one loop over its word (key_order_names.rs). A class
        // object's word lists them its own way (class_order.rs).
        if let Some(wp) = self.class_word_place(vp, ty) {
            let pairs: Vec<(u32, (String, bool))> = (items.into_iter())
                .map(|(i, name, optional)| (i, (name, optional)))
                .collect();
            let refs: Vec<&(u32, (String, bool))> = pairs.iter().collect();
            self.class_each_key(wp, ty, &refs, &mut |lw, (name, optional)| {
                let index = pairs.iter().find(|p| p.1 .0 == *name).map_or(0, |p| p.0);
                lw.push_field_key(vp, ty, (index, name, *optional), (&arr, str_));
            });
            return ap;
        }
        let Some(wp) = self.order_place(vp, ty) else {
            for (index, name, optional) in &items {
                self.push_field_key(vp, ty, (*index, name, *optional), (&arr, str_));
            }
            return ap;
        };
        let groups: Vec<u8> = items.iter().map(|k| self.key_group(d, k.0)).collect();
        for g in 0..3 {
            let of_group = (items.iter().zip(&groups)).filter(|(_, &kg)| kg == g);
            match g {
                1 => {
                    let words: Vec<&(u32, String, bool)> = of_group.map(|(k, _)| k).collect();
                    self.push_word_keys(&wp, vp, ty, &words, (&arr, str_));
                }
                _ => {
                    for ((index, name, optional), _) in of_group {
                        self.push_field_key(vp, ty, (*index, name, *optional), (&arr, str_));
                    }
                }
            }
        }
        ap
    }

    /// The keys of the error at `vp` (of type `ty`, class `d`): `keys` ([`Cx::error_keys`]), its
    /// own `name` only once it is set.
    pub(super) fn error_field_keys(
        &mut self,
        vp: &Place,
        ty: TyId,
        d: hir::DefId,
        keys: &[u32],
    ) -> Place {
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let v = self.array_lit(&[], sa);
        let svt = self.cx.ty(sa);
        let ap = Place::local(self.copy_to_temp(v, svt));
        let arr = self.content(&ap, sa);
        let fields = &self.cx.adt_def(d).fields;
        let items: Vec<(u32, String, bool)> = (keys.iter())
            .map(|&i| (i, &fields[i as usize]))
            .map(|(i, f)| (i, f.name.clone(), f.declared_only))
            .collect();
        for (i, name, optional) in items {
            if self.cx.is_error_name(d, i) {
                let named = self.error_named(vp, ty, d);
                let (yes, no) = (self.new_block(), self.new_block());
                match named {
                    Some(named) => self.branch(named, yes, no),
                    None => self.goto(yes),
                }
                self.switch_to(yes);
                let lit = self.str_lit("name");
                self.push_value(&arr, str_, lit);
                self.goto(no);
                self.switch_to(no);
            } else if !velt_sema::property_order::is_hidden_key(&name) {
                self.push_field_key(vp, ty, (i, &name, optional), (&arr, str_));
            }
        }
        ap
    }

    /// Pushes key `name` of field `index` of the value at `vp` (of `ty`) onto `arr` (of
    /// `string`s, `str_`), unless the field is `optional` and absent.
    fn push_field_key(
        &mut self,
        vp: &Place,
        ty: TyId,
        (index, name, optional): (u32, &str, bool),
        (arr, str_): (&Place, TyId),
    ) {
        {
            let skip = optional.then(|| {
                let present = self.key_there(vp, ty, index);
                let (yes, no) = (self.new_block(), self.new_block());
                self.branch(present, yes, no);
                self.switch_to(yes);
                no
            });
            let lit = self.str_lit(name);
            self.push_value(arr, str_, lit);
            if let Some(no) = skip {
                self.goto(no);
                self.switch_to(no);
            }
        }
    }

    /// Is the key of the optional field `index` of the value at `vp` (of `ty`) there?
    fn key_there(&mut self, vp: &Place, ty: TyId, index: u32) -> Operand {
        let fp = self.field_place(vp, ty, index);
        // A class's declared field: by its rank (class_order.rs).
        if let Some(present) = self.class_present(&fp, ty, index) {
            return present;
        }
        if let Some(slot) = self.cx.presence_slot(ty, index) {
            let mut f = fp;
            if let Some(vir::Proj::Field(x)) = f.proj.last_mut() {
                *x = slot;
            }
            return Operand::Copy(f);
        }
        let fty = self.cx.member_ty(ty, index);
        // An optional `any` field holds its own `undefined` when absent.
        if self.cx.is_dynamic(fty) {
            self.any_defined(&fp)
        } else {
            self.option_is_some(&fp, fty)
        }
    }

    /// How many keys [`Self::field_keys`] lists of the object at `vp` of the object type `ty`.
    pub(super) fn field_key_count(&mut self, vp: &Place, ty: TyId, d: hir::DefId) -> Operand {
        let keys = self.listed_keys(d, 0);
        let always = keys.iter().filter(|k| !k.2).count();
        let mut n = cint(always as i128, Ty::U64);
        for (_, i, _) in keys.into_iter().filter(|k| k.2) {
            let there = self.key_there(vp, ty, i as u32);
            let there = self.rvalue_temp(Ty::U64, Rvalue::Cast(there, Ty::U64));
            n = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, n, there));
        }
        n
    }

    /// The number of fields of class `d` that its nearest standard library base class
    /// declares (0 without one).
    pub(super) fn std_base_fields(&mut self, d: hir::DefId) -> usize {
        let mut cur = self.cx.adt_def(d).base;
        while let Some(b) = cur {
            let TyKind::Adt(bd, _) = self.cx.kind(b) else {
                break;
            };
            let a = self.cx.adt_def(bd);
            if a.name
                .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
            {
                return a.fields.len();
            }
            cur = a.base;
        }
        0
    }

    /// `Object.keys(r)` of a `Record<string, V>`: its `[RECORD_KEY_NAMES]()`.
    fn any_keys_record(&mut self, data: vir::Local, out: &Place, ty: TyId) {
        let Some((v, _)) = self.record_names(data, ty) else {
            return self.ret_status(ST_UNSUPPORTED);
        };
        self.store(out.clone(), v);
        self.ret_status(ST_OK);
    }

    /// `[RECORD_KEY_NAMES]()` of the record of type `ty`: an owned `string[]`, and its type.
    pub(super) fn record_names(&mut self, data: vir::Local, ty: TyId) -> Option<(Operand, TyId)> {
        let names = self.plain_adt(ty).and_then(|(d, _)| {
            self.dyn_members_of(d).into_iter().find(|m| {
                m.name == velt_common::std_key!(record_key_names) && m.kind == DynMemberKind::Method
            })
        });
        let r = names.and_then(|m| self.ready(ty, &m))?;
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let boxed = Place::local(self.temp(avt));
        let this = self.any_this(data, ty);
        self.any_invoke(&r, this, vec![], &boxed);
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        // A list std made for this call, taken out as it is: no view of an array the program holds,
        // which would make every `string[]` of the program one that may be (`note_array_view`).
        let std = std::mem::replace(&mut self.cx.shapes.std_glue, true);
        let v = self.any_unbox(&boxed, any, sa);
        self.cx.shapes.std_glue = std;
        Some((v, sa))
    }
}

/// `TAG_UNDEFINED` is the lowest tag: the `<= TAG_NULL` test above covers both nothings.
const _: () = assert!(TAG_UNDEFINED < TAG_NULL);
