//! Reflection on `any` values (velt/reflect, https://veltlang.com/docs/std/reflect/): what a dynamic value holds
//! and the entries it lists, read through slot 18 of the descriptor, `AnyReflect (data, op,
//! index, text: *string, value: *any) -> u64`, present only when the program reflects
//! (`Boxing::any_reflect`). It is the runtime type description any library may read; std's
//! `JSON.stringify` of an `any` is Velt code over it (std/encoding/json/any.velt).
//!
//! | op | does | answers |
//! |---|---|---|
//! | `OP_INFO` | `*text` = `"<kind>\|<repr>\|<name>\|<hooks>"` (static) | 0 |
//! | `OP_COUNT` | | the number of entries, or `u64::MAX` when they cannot be listed |
//! | `OP_NAME` | `*text` = the name of entry `index` | 0 |
//! | `OP_VALUE` | `*value` = the value of entry `index` | 0, or 1 when its getter threw what is in `*value` |
//! | `OP_HOOK` | `*value` = what the class's `toJSON(*text)` returns (`undefined` without one); for a proxy, the value its traps give (`Proxy[PROXY_JSON]`); for a `Map` or `Record` with string keys and `*text` = U+0001 `size`, its live entries' count | 0, or 1 when the `toJSON` or a trap threw what is in `*value` |
//! | `OP_OPTIONAL` | | 1 when entry `index` is a field that may be absent (an object or struct type's optional field, not a class's; read from the type: no getter runs), else 0 |
//!
//! Entries: the fields of an object, class or struct in JavaScript's key order (ES private
//! fields, symbol keys and functions left out; an object literal's getter is run for its
//! value; an absent optional field is `undefined`), the elements of an array or a tuple (no
//! names), the entry positions of a `Map` with string keys or of a `Record` with string keys
//! (insertion order: a deleted entry has the name `""` and the value `undefined`), and the
//! value a `shared` cell holds, a typed array's elements, named `"0"`, `"1"`, … as Node's own
//! keys (`any_reflect_typed.rs`), and the entry slots of a `Set` (its elements, named `"value"`)
//! or of a `Map` with other keys (keys and values alternating, named `"key"` and `"value"`), and
//! of a program's subclass of either without fields of its own, a deleted slot named `""` holding
//! `undefined` (`any_reflect_keyed.rs`). A class value is described by its own class (its class
//! id), not the static type it was boxed as.

use velt_sema::hir::{self, DefId, Nothing, TyId, TyKind};

use super::glue::Glue;
use super::hooks::Hook;
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Callee, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

#[path = "any_reflect_typed.rs"]
mod typed;

#[path = "any_reflect_keyed.rs"]
mod keyed;

#[path = "any_reflect_info.rs"]
mod info;

pub(super) const SLOT_REFLECT: i128 = 18;

pub(super) const OP_INFO: i128 = 0;
pub(super) const OP_COUNT: i128 = 1;
pub(super) const OP_NAME: i128 = 2;
pub(super) const OP_VALUE: i128 = 3;
pub(super) const OP_HOOK: i128 = 4;
pub(super) const OP_OPTIONAL: i128 = 5;

/// The key `OP_HOOK` answers a `Map`'s or `Record`'s live entries' count for (no `toJSON` call
/// passes it: JSON keys are what a program writes, and this one starts with U+0001).
const SIZE_KEY: &str = "\u{1}size";

/// The `stdUsed` name std/lang/equal/by_name.velt notes where it asks a `Map` or `Record` held as
/// `any` for `SIZE_KEY` (comparing maps by name that list an entry `""` holding `undefined`).
const NAMED_SIZE: &str = "namedSize";

/// `OP_COUNT`'s answer for a value whose entries cannot be listed.
const UNLISTED: i128 = -1;

/// Field indexes of the prelude `Map` (glue/format_map.rs; std/prelude/map.velt): its live
/// entries' count, its keys, its values.
const MAP_SIZE: u32 = 0;
const MAP_KEYS: u32 = 1;
const MAP_VALUES: u32 = 2;

/// `OP_VALUE`'s and `OP_HOOK`'s answer when the program's code they ran (a getter, a `toJSON`)
/// threw: the error is in `*value`.
pub(super) const THREW: i128 = 1;

/// What `OP_NAME` / `OP_VALUE` read for a type.
enum Entries {
    /// None (a number, a string, …): count 0.
    None,
    /// Cannot be listed: count -1.
    Unlisted,
    /// The fields (indexes into the definition's fields) of a struct, class or object.
    Fields(DefId, Vec<u32>),
    Array(TyId),
    Tuple(Vec<TyId>),
    /// A `Map<string, V>` (the map's type), or a `Record<string, V>` (its map in field 0).
    Map {
        record: bool,
        map: TyId,
        v: TyId,
    },
    Shared(TyId),
    /// A typed array: its class, the std typed array class it is or extends (whose `length` and
    /// elements are listed), and the class's own fields past that one's (`any_reflect_typed.rs`).
    Elements(DefId, DefId, Vec<u32>),
    /// A std `Set` (`set`, with its `Map<T, bool>`) or a `Map` with keys that are not strings:
    /// its slots, a set's `"value"`s or a map's `"key"` and `"value"` pairs (`any_reflect_keyed.rs`).
    Keyed {
        set: bool,
        map: TyId,
        k: TyId,
        v: TyId,
    },
}

impl FnLower<'_, '_> {
    /// One of the `AnyReflect*` intrinsics: `op` on the `any` `a` (with `index` or the key
    /// `key`), the result of type `ty`.
    pub(super) fn any_reflect(
        &mut self,
        a: &hir::Expr,
        op: i128,
        arg: Option<&hir::Expr>,
        ty: TyId,
    ) -> Operand {
        self.cx.note_any_reflect();
        let (data, desc) = self.any_receiver(a);
        let arg = arg.map(|e| (self.sub(e.ty), self.expr(e)));
        if self.dead() {
            return super::unit();
        }
        let str_ty = self.cx.str_ty();
        let text = self.temp(Ty::Agg(STR_AGG));
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let value = self.temp(avt);
        let mut index = cint(0, Ty::U64);
        let mut text_arg = self.addr(Place::local(text));
        match (op, arg) {
            (OP_NAME | OP_VALUE | OP_OPTIONAL, Some((t, v))) => {
                let vt = self.cx.ty(t);
                index = self.cast_to(v, vt, Ty::U64);
            }
            (OP_HOOK, Some((t, v))) => {
                let p = self.place_of(v, t);
                text_arg = self.addr(p);
            }
            _ => {}
        }
        let value_arg = self.addr(Place::local(value));
        let f = self.dispatch(desc, SLOT_REFLECT);
        let out = Place::local(self.temp(Ty::U64));
        let callee = Callee::Ptr {
            target: f,
            params: vec![Ty::Ptr, Ty::U64, Ty::U64, Ty::Ptr, Ty::Ptr],
            ret: Ty::U64,
        };
        let args = vec![data, cint(op, Ty::U64), index, text_arg, value_arg];
        self.call(callee, args, Some(out.clone()), false);
        match op {
            OP_INFO | OP_NAME => self.owned_result(Some(text), str_ty),
            OP_COUNT => self.rvalue_temp(Ty::I64, Rvalue::Cast(Operand::Copy(out), Ty::I64)),
            OP_OPTIONAL => {
                let ne = Rvalue::Binary(BinOp::Ne, Operand::Copy(out), cint(0, Ty::U64));
                self.rvalue_temp(Ty::Bool, ne)
            }
            _ => {
                let _ = ty;
                self.reflect_threw(out, &Place::local(value));
                self.owned_result(Some(value), any)
            }
        }
    }

    /// `ToAny(x)` (`boxed_any`): a share of `x` boxed into a new `any`.
    pub(super) fn boxed_any(&mut self, x: &hir::Expr) -> Operand {
        let t = self.sub(x.ty);
        let v = self.expr(x);
        let any = self.cx.any_ty();
        if self.dead() {
            return super::unit();
        }
        let s = self.share_value(v, t);
        let avt = self.cx.ty(any);
        let out = self.temp(avt);
        let zero = self.zero_value(avt);
        self.assign(Place::local(out), Rvalue::Use(zero));
        self.any_into(s, t, any, &Place::local(out));
        self.owned_result(Some(out), any)
    }

    /// `Identity(x)`: the address of the object, box or array `x` is, else 0.
    pub(super) fn identity_of(&mut self, x: &hir::Expr) -> Operand {
        let t = self.sub(x.ty);
        let v = self.expr(x);
        if self.dead() {
            return cint(0, Ty::U64);
        }
        if self.cx.is_dynamic(t) {
            let p = self.place_of(v, t);
            let desc = Operand::Copy(proj(&p, Proj::Field(1)));
            let tag = self.any_tag_of(desc);
            // Objects (7) and functions (6) have an identity; primitives none.
            let has = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(
                    BinOp::Ge,
                    tag,
                    cint(super::any::TAG_FUNCTION as i128, Ty::U64),
                ),
            );
            let out = Place::local(self.temp(Ty::U64));
            self.assign(out.clone(), Rvalue::Use(cint(0, Ty::U64)));
            let (yes, done) = (self.new_block(), self.new_block());
            self.branch(has, yes, done);
            self.switch_to(yes);
            let data = Operand::Copy(proj(&p, Proj::Field(0)));
            self.assign(out.clone(), Rvalue::Cast(data, Ty::U64));
            self.goto(done);
            self.switch_to(done);
            return Operand::Copy(out);
        }
        if self.cx.ty(t) != Ty::Ptr {
            return cint(0, Ty::U64);
        }
        let p = self.count_ptr(v, t);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64))
    }
}

impl FnLower<'_, '_> {
    /// The body of the reflection slot (module docs) for `ty`.
    pub(super) fn any_reflect_glue(&mut self, args: &[vir::Local], ty: TyId) {
        self.push_scope(ScopeKind::Block);
        self.any_reflect_body(args, ty);
        self.scopes.pop();
    }

    fn any_reflect_body(&mut self, args: &[vir::Local], ty: TyId) {
        let [data, op, index, text, value] = [args[0], args[1], args[2], args[3], args[4]];
        if let Some((d, _)) = self.plain_adt(ty) {
            self.any_subclass_dispatch_as(Glue::AnyReflect, ty, d, args, (Ty::U64, UNLISTED));
        }
        let entries = self.reflect_entries(ty);
        let blocks: Vec<vir::BlockId> = (0..6).map(|_| self.new_block()).collect();
        let cases = (0..6).map(|i| (i as i128, blocks[i])).collect();
        self.terminate(Terminator::Switch {
            value: Operand::Copy(Place::local(op)),
            cases,
            default: blocks[0],
        });
        let tp = Place {
            local: text,
            proj: vec![Proj::Deref(Ty::Agg(STR_AGG))],
        };
        let vp = self.any_out(value);
        // Info.
        self.switch_to(blocks[OP_INFO as usize]);
        let info = self.reflect_info(ty);
        let s = self.str_lit(&info);
        self.assign(tp.clone(), Rvalue::Use(s));
        self.ret_u64(0);
        // Count.
        self.switch_to(blocks[OP_COUNT as usize]);
        self.reflect_count(data, ty, &entries);
        // Name.
        self.switch_to(blocks[OP_NAME as usize]);
        self.reflect_entry(data, index, ty, &entries, Some(&tp), None);
        // Value.
        self.switch_to(blocks[OP_VALUE as usize]);
        self.reflect_entry(data, index, ty, &entries, None, Some(&vp));
        // Optional: asked of a type with an optional field only (else no entry is one).
        self.switch_to(blocks[OP_OPTIONAL as usize]);
        if self.lists_optional(&entries) {
            self.reflect_entry(data, index, ty, &entries, None, None);
        } else {
            self.ret_u64(0);
        }
        // Hook.
        self.switch_to(blocks[OP_HOOK as usize]);
        if self.is_proxy(ty) {
            // A proxy: the value its traps give in Node's order (`Proxy[PROXY_JSON]`).
            let r = self.proxy_receiver(data, ty);
            let any = self.cx.any_ty();
            let key = velt_common::std_key!(proxy_json);
            let threw = cint(THREW, Ty::U64);
            if !self.proxy_invoke_catching(key, (data, ty), vec![(r, any)], &vp, threw) {
                self.any_nothing_into(Nothing::Undefined, &vp);
            }
            return self.ret_u64(0);
        }
        // Only a program that compares sets or keyed maps (velt_sema `ANY_COLLECTIONS`), or maps
        // by name that list an entry `""` holding `undefined` (`NAMED_SIZE`), asks.
        let asked = self.cx.std_used(velt_sema::ANY_COLLECTIONS) || self.cx.std_used(NAMED_SIZE);
        if let (Entries::Map { record, map, .. }, true) = (&entries, asked) {
            // A `Map` or `Record` with string keys asked for `SIZE_KEY`: its live entries' count,
            // which tells a live entry of the key `""` holding `undefined` from a deleted one (both
            // list as `""`; std/lang/equal/collections.velt and by_name.velt).
            let other = self.on_key(text, SIZE_KEY);
            let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
            let (mp, map) = self.reflect_map(data, ty, (*record, *map), |lw| {
                let n = Rvalue::Cast(cint(0, Ty::U64), Ty::F64);
                let n = lw.rvalue_temp(Ty::F64, n);
                lw.reflect_box(n, f64_, &vp, false);
                lw.ret_u64(0);
            });
            let n = Operand::Copy(self.field_place(&mp, map, MAP_SIZE));
            let n = self.rvalue_temp(Ty::F64, Rvalue::Cast(n, Ty::F64));
            self.reflect_box(n, f64_, &vp, false);
            self.ret_u64(0);
            self.switch_to(other);
        }
        match self.hook(ty, Hook::ToJson) {
            Some(m) => {
                let obj = self.any_value_place(data, ty);
                let key = tp;
                let obj = Operand::Copy(obj);
                let any = self.cx.any_ty();
                match self.hook_throws(m, ty) {
                    Some(e) => {
                        let threw = cint(THREW, Ty::U64);
                        let rty = self.hook_result(m, ty);
                        let v = self.call_catching_as(e, &vp, threw, vec![], |lw| {
                            let (res, _) = lw.call_hook(m, obj, ty, Some(&key));
                            Operand::Copy(res)
                        });
                        self.any_into(v, rty, any, &vp);
                    }
                    None => {
                        let (res, rty) = self.call_hook(m, obj, ty, Some(&key));
                        self.any_into(Operand::Copy(res), rty, any, &vp);
                    }
                }
            }
            None => self.any_nothing_into(Nothing::Undefined, &vp),
        }
        self.ret_u64(0);
    }

    fn ret_u64(&mut self, v: i128) {
        self.terminate(Terminator::Return(cint(v, Ty::U64)));
    }

    fn reflect_entries(&mut self, ty: TyId) -> Entries {
        // A lock's value is read only under its lock (`reflect_boxable`).
        if self.is_proxy(ty) || self.fn_props(ty) || self.cx.is_lock(ty) {
            return Entries::Unlisted;
        }
        if let Some((k, v)) = self.prelude_record(ty) {
            if !matches!(self.cx.kind(k), TyKind::Str) || !self.reflect_boxable(v) {
                return Entries::Unlisted;
            }
            // Field 0 is `Map<string, V> | null` (`record_map`).
            let field = self.cx.adt_field_tys(ty)[0];
            let map = match self.cx.kind(field) {
                TyKind::Option(m, _) => m,
                _ => crate::lower::ice("Record field 0 is not a `Map | null`"),
            };
            return Entries::Map {
                record: true,
                map,
                v,
            };
        }
        if let Some(keyed) = self.reflect_keyed_entries(ty) {
            return keyed;
        }
        if let Some((_, v)) = self.prelude_map(ty) {
            if !self.reflect_boxable(v) {
                return Entries::Unlisted;
            }
            return Entries::Map {
                record: false,
                map: ty,
                v,
            };
        }
        match self.cx.kind(ty) {
            TyKind::Array(e) if self.reflect_boxable(e) => Entries::Array(e),
            TyKind::Tuple(es) if es.iter().all(|e| self.reflect_boxable(*e)) => Entries::Tuple(es),
            TyKind::Shared(e) if self.reflect_boxable(e) => Entries::Shared(e),
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Shared(_) => Entries::Unlisted,
            TyKind::Adt(d, _) if self.reflect_typed_array(d) => self.reflect_typed_entries(ty, d),
            TyKind::Adt(d, _) if matches!(self.cx.hir.def(d), hir::Def::Adt(_)) => {
                // A std class JSON writes as `{}` lists no entries, a subclass of one its own
                // fields only, as Node lists their own keys.
                let first = match self.reflect_empty_base(d) {
                    Some(b) => self.cx.adt_def(b).fields.len(),
                    _ if self.cx.adt_def(d).opaque => return Entries::Unlisted,
                    _ => 0,
                };
                let a = self.cx.adt_def(d);
                let names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
                // In the order the program's literals add the keys in (key_order.rs).
                // A subclass of a std class lists its own fields in declaration order.
                let added: Vec<usize> = match self.cx.key_order(d) {
                    Some(o) if first == 0 => o.iter().map(|&i| i as usize).collect(),
                    _ => (first..names.len()).collect(),
                };
                let order = velt_sema::property_order::js_key_order(
                    &added.iter().map(|&i| names[i].as_str()).collect::<Vec<_>>(),
                );
                let mut out = vec![];
                for i in order.into_iter().map(|k| added[k]) {
                    let name = &names[i];
                    if velt_sema::property_order::is_hidden_key(name) {
                        continue;
                    }
                    let fty = self.cx.member_ty(ty, i as u32);
                    if self.holds_literal_getter(ty, name) {
                        out.push(i as u32);
                        continue;
                    }
                    let optional = self.cx.adt_def(d).fields[i].optional;
                    if self.reflect_function(fty) || self.reflect_never(fty, optional) {
                        continue;
                    }
                    if !self.reflect_boxable(fty) {
                        return Entries::Unlisted;
                    }
                    out.push(i as u32);
                }
                Entries::Fields(d, out)
            }
            TyKind::Dyn(..) | TyKind::Promise(..) | TyKind::Simd(_) => Entries::Unlisted,
            TyKind::Adt(..) => Entries::Unlisted,
            _ => Entries::None,
        }
    }

    /// Answers `OP_COUNT`.
    fn reflect_count(&mut self, data: vir::Local, ty: TyId, entries: &Entries) {
        match entries {
            Entries::None => self.ret_u64(0),
            Entries::Unlisted => self.ret_u64(UNLISTED),
            Entries::Fields(d, fields) => {
                // A field an object type's instance has as `void` (#1411) keeps no value.
                if self.cx.adt_def(*d).kind == hir::AdtKind::Anon {
                    for &i in fields {
                        let fty = self.cx.member_ty(ty, i);
                        if matches!(self.cx.kind(fty), TyKind::Unit) {
                            let name = self.cx.adt_def(*d).fields[i as usize].name.clone();
                            self.void_field_panic(&name);
                            return self.ret_u64(UNLISTED);
                        }
                    }
                }
                self.ret_u64(fields.len() as i128)
            }
            Entries::Tuple(es) => self.ret_u64(es.len() as i128),
            Entries::Shared(_) => self.ret_u64(1),
            Entries::Elements(_, std, fields) => {
                self.reflect_typed_count(data, ty, *std, fields.len())
            }
            Entries::Keyed { set, map, .. } => self.reflect_keyed_count(data, ty, (*set, *map)),
            Entries::Array(_) => {
                let vp = self.any_value_place(data, ty);
                let arr = self.content(&vp, ty);
                let len = Operand::Copy(proj(&arr, Proj::Field(1)));
                self.terminate(Terminator::Return(len));
            }
            Entries::Map { record, map, .. } => {
                let (mp, map) = self.reflect_map(data, ty, (*record, *map), |lw| lw.ret_u64(0));
                let tys = self.cx.adt_field_tys(map);
                let keys = self.field_place(&mp, map, MAP_KEYS);
                let keys = self.content(&keys, tys[MAP_KEYS as usize]);
                let len = Operand::Copy(proj(&keys, Proj::Field(1)));
                self.terminate(Terminator::Return(len));
            }
        }
    }

    /// The `Map` of a map or record value: its place and type. A record with no map yet answers
    /// what `none` returns from the function.
    fn reflect_map(
        &mut self,
        data: vir::Local,
        ty: TyId,
        (record, map): (bool, TyId),
        none: impl FnOnce(&mut Self),
    ) -> (Place, TyId) {
        let vp = self.any_value_place(data, ty);
        if !record {
            return (vp, map);
        }
        // A record view's mirror up to date first (record_view.rs).
        self.record_view_sync_glue(&vp, ty);
        let (some, mp, map) = self.record_map(&vp, ty);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(some, yes, no);
        self.switch_to(no);
        none(self);
        self.switch_to(yes);
        (mp, map)
    }

    /// Answers `OP_NAME` (into `text`) or `OP_VALUE` (into `value`) for entry `index`.
    fn reflect_entry(
        &mut self,
        data: vir::Local,
        index: vir::Local,
        ty: TyId,
        entries: &Entries,
        text: Option<&Place>,
        value: Option<&Place>,
    ) {
        let i = Operand::Copy(Place::local(index));
        match entries {
            Entries::Fields(d, fields) => {
                let blocks: Vec<vir::BlockId> = fields.iter().map(|_| self.new_block()).collect();
                let none = self.new_block();
                // An object with its own key order: entry `i` is the field its word lists there
                // (key_order_word.rs); else the type's `i`-th.
                let own = match self.cx.order_slot(ty) {
                    Some(_) => {
                        let tv = self.any_value_place(data, ty);
                        self.listed_field_at(&tv, ty, fields, i.clone())
                    }
                    None => None,
                };
                let (i, cases) = match own {
                    Some(f) => (
                        f,
                        (fields.iter().zip(&blocks))
                            .map(|(&f, b)| (i128::from(f), *b))
                            .collect(),
                    ),
                    None => (
                        i,
                        (blocks.iter().enumerate())
                            .map(|(k, b)| (k as i128, *b))
                            .collect(),
                    ),
                };
                self.terminate(Terminator::Switch {
                    value: i,
                    cases,
                    default: none,
                });
                for (&f, b) in fields.iter().zip(blocks) {
                    self.switch_to(b);
                    let name = self.cx.adt_def(*d).fields[f as usize].name.clone();
                    if let Some(tp) = text {
                        let s = self.str_lit(&name);
                        self.assign(tp.clone(), Rvalue::Use(s));
                    }
                    if let Some(vp) = value {
                        self.reflect_field_value(data, ty, f, &name, vp);
                    }
                    self.ret_field(*d, f, text, value);
                }
                self.switch_to(none);
                self.reflect_nothing(text, value);
            }
            Entries::Tuple(es) => {
                let blocks: Vec<vir::BlockId> = es.iter().map(|_| self.new_block()).collect();
                let none = self.new_block();
                let cases = (blocks.iter().enumerate())
                    .map(|(k, b)| (k as i128, *b))
                    .collect();
                self.terminate(Terminator::Switch {
                    value: i,
                    cases,
                    default: none,
                });
                for (k, (&e, b)) in es.iter().zip(blocks).enumerate() {
                    self.switch_to(b);
                    if let Some(tp) = text {
                        let s = self.str_lit("");
                        self.assign(tp.clone(), Rvalue::Use(s));
                    }
                    if let Some(vp) = value {
                        let tv = self.any_value_place(data, ty);
                        let fp = self.field_place(&tv, ty, k as u32);
                        self.reflect_box(Operand::Copy(fp), e, vp, false);
                    }
                    self.ret_u64(0);
                }
                self.switch_to(none);
                self.reflect_nothing(text, value);
            }
            Entries::Array(e) => {
                let vp0 = self.any_value_place(data, ty);
                let arr = self.content(&vp0, ty);
                let len = Operand::Copy(proj(&arr, Proj::Field(1)));
                let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len));
                let (yes, no) = (self.new_block(), self.new_block());
                self.branch(inside, yes, no);
                self.switch_to(yes);
                if let Some(tp) = text {
                    let s = self.str_lit("");
                    self.assign(tp.clone(), Rvalue::Use(s));
                }
                if let Some(vp) = value {
                    let ep = self.elem_place(&arr, i, *e);
                    self.reflect_box(Operand::Copy(ep), *e, vp, false);
                }
                self.ret_u64(0);
                self.switch_to(no);
                self.reflect_nothing(text, value);
            }
            Entries::Shared(e) => {
                if let Some(tp) = text {
                    let s = self.str_lit("");
                    self.assign(tp.clone(), Rvalue::Use(s));
                }
                if let Some(vp) = value {
                    let sp = self.any_value_place(data, ty);
                    let bx = self.cx.shared_box(*e);
                    let inner = proj(&proj(&sp, Proj::Deref(Ty::Agg(bx))), Proj::Field(1));
                    self.reflect_box(Operand::Copy(inner), *e, vp, false);
                }
                self.ret_u64(0);
            }
            Entries::Map { record, map, v } => {
                let (mp, map) = self.reflect_map(data, ty, (*record, *map), |lw| {
                    lw.reflect_nothing(text, value)
                });
                let tys = self.cx.adt_field_tys(map);
                let keys = self.field_place(&mp, map, MAP_KEYS);
                let keys = self.content(&keys, tys[MAP_KEYS as usize]);
                let values = self.field_place(&mp, map, MAP_VALUES);
                let values = self.content(&values, tys[MAP_VALUES as usize]);
                let TyKind::Array(slot_t) = self.cx.kind(tys[MAP_VALUES as usize]) else {
                    super::ice("Map.entryValues is not an array")
                };
                let len = Operand::Copy(proj(&keys, Proj::Field(1)));
                let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len));
                let (yes, no) = (self.new_block(), self.new_block());
                self.branch(inside, yes, no);
                self.switch_to(yes);
                let slot = self.elem_place(&values, i.clone(), slot_t);
                let (live, vplace) = self.map_entry_live(&mp, map, (i.clone(), &slot, slot_t, *v));
                let (live_bb, dead_bb) = (self.new_block(), self.new_block());
                self.branch(live, live_bb, dead_bb);
                self.switch_to(live_bb);
                if let Some(tp) = text {
                    let str_ty = self.cx.str_ty();
                    let kp = self.elem_place(&keys, i, str_ty);
                    let k = self.share_value(Operand::Copy(kp), str_ty);
                    self.assign(tp.clone(), Rvalue::Use(k));
                }
                if let Some(vp) = value {
                    self.reflect_box(Operand::Copy(vplace), *v, vp, false);
                }
                self.ret_u64(0);
                self.switch_to(dead_bb);
                self.reflect_nothing(text, value);
                self.switch_to(no);
                self.reflect_nothing(text, value);
            }
            Entries::Elements(d, std, fields) => {
                self.reflect_typed_entry((data, index), ty, (*d, *std, fields), text, value)
            }
            Entries::Keyed { set, map, k, v } => {
                let at = (data, index);
                self.reflect_keyed_entry(at, ty, (*set, *map, *k, *v), text, value)
            }
            Entries::None | Entries::Unlisted => self.reflect_nothing(text, value),
        }
    }

    /// No entry: the name `""`, the value `undefined`.
    fn reflect_nothing(&mut self, text: Option<&Place>, value: Option<&Place>) {
        if let Some(tp) = text {
            let s = self.str_lit("");
            self.assign(tp.clone(), Rvalue::Use(s));
        }
        if let Some(vp) = value {
            self.any_nothing_into(Nothing::Undefined, vp);
        }
        self.ret_u64(0);
    }

    /// Returns from the entry block of field `f` of `d`: 0 once its name or value is written;
    /// asked neither (`OP_OPTIONAL`), 1 for a field that may be absent.
    fn ret_field(&mut self, d: DefId, f: u32, text: Option<&Place>, value: Option<&Place>) {
        let asked = text.is_none() && value.is_none();
        self.ret_u64(i128::from(asked && self.may_be_absent(d, f)));
    }

    /// Whether field `f` of `d` may be absent, as `Object.keys` lists it (any_keys.rs): an
    /// optional or out-of-line field of an object or struct type. A class's optional field is an
    /// own property holding `undefined` (ES2022 class fields), so it is always there, unless the
    /// class only declares it (`FieldDef::declared_only`).
    fn may_be_absent(&self, d: DefId, f: u32) -> bool {
        let a = self.cx.adt_def(d);
        let field = &a.fields[f as usize];
        (a.kind != hir::AdtKind::Class && (field.optional || field.cell)) || field.declared_only
    }

    /// Whether `entries` list a field that may be absent (`OP_OPTIONAL`).
    fn lists_optional(&self, entries: &Entries) -> bool {
        let (d, fields) = match entries {
            Entries::Fields(d, fields) | Entries::Elements(d, _, fields) => (*d, fields),
            _ => return false,
        };
        fields.iter().any(|&f| self.may_be_absent(d, f))
    }

    /// A share of the value at `p` (of type `t`) boxed into `out`; `absent`: a `T | null` that
    /// is empty is `undefined` (a left-out optional field).
    fn reflect_box(&mut self, p: Operand, t: TyId, out: &Place, absent: bool) {
        let v = self.share_value(p, t);
        let any = self.cx.any_ty();
        if matches!(self.cx.kind(t), TyKind::Shared(_)) {
            return self.any_box_into(v, t, out);
        }
        if self.cx.any_boxable(t) && !self.is_enum(t) {
            return self.any_box_with(v, t, out, absent);
        }
        self.any_into(v, t, any, out);
    }

    /// The value of field `f` (named `name`) of the struct, class or object held at `data`.
    fn reflect_field_value(&mut self, data: vir::Local, ty: TyId, f: u32, name: &str, out: &Place) {
        if self.holds_literal_getter(ty, name) {
            let vp = self.any_value_place(data, ty);
            match self.run_literal_getter(&vp, ty, name, out, cint(THREW, Ty::U64)) {
                Some(got) => {
                    let v = Operand::Copy(got);
                    self.assign(out.clone(), Rvalue::Use(v));
                }
                None => self.any_nothing_into(Nothing::Undefined, out),
            }
            return;
        }
        let vp = self.any_value_place(data, ty);
        let fty = self.cx.member_ty(ty, f);
        let (d, _) = self
            .plain_adt(ty)
            .unwrap_or_else(|| super::ice("fields of a non-ADT"));
        let optional = self.cx.adt_def(d).fields[f as usize].optional;
        let fp = self.field_place(&vp, ty, f);
        // A field a constructor let escape unset is `undefined` (unset_reads.rs).
        let after = self.when_unset(&fp, ty, f, |lw| {
            lw.any_nothing_into(Nothing::Undefined, out);
        });
        self.reflect_field_rest(&fp, ty, f, (fty, optional), out);
        self.unset_join(after);
    }

    /// [`Self::reflect_field_value`] of field `f` at `fp`, a field that holds a value.
    fn reflect_field_rest(
        &mut self,
        fp: &Place,
        ty: TyId,
        f: u32,
        (fty, optional): (TyId, bool),
        out: &Place,
    ) {
        let fp = fp.clone();
        // Held out of line: the cell's value while it is there, else `undefined`.
        if let Some((cell, value)) = self.cx.cell_field(ty, f) {
            let present = self.option_is_some(&fp, fty);
            let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(present, yes, no);
            self.switch_to(yes);
            let cp = self.cell_value_place(&fp, fty, cell);
            self.reflect_box(Operand::Copy(cp), value, out, true);
            self.goto(done);
            self.switch_to(no);
            self.any_nothing_into(Nothing::Undefined, out);
            self.goto(done);
            self.switch_to(done);
            return;
        }
        // `a?: T | null`: absent is `undefined`, present `null` is `null`.
        if let Some(slot) = self.cx.presence_slot(ty, f) {
            let mut flag = fp.clone();
            if let Some(Proj::Field(x)) = flag.proj.last_mut() {
                *x = slot;
            }
            let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(Operand::Copy(flag), yes, no);
            self.switch_to(yes);
            self.reflect_box(Operand::Copy(fp.clone()), fty, out, false);
            self.goto(done);
            self.switch_to(no);
            self.any_nothing_into(Nothing::Undefined, out);
            self.goto(done);
            self.switch_to(done);
            return;
        }
        // A weak field: its target (weak_fields.rs), shared again by the box and released here.
        if self.cx.weak_field(ty, f).is_some() {
            let v = self.weak_value(fp, fty);
            let vp = self.place_of(v, fty);
            self.reflect_box(Operand::Copy(vp.clone()), fty, out, optional);
            self.drop_glue(vp, fty);
            return;
        }
        self.reflect_box(Operand::Copy(fp), fty, out, optional);
    }
}
