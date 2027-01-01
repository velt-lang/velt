//! `key in x` on an `any` (`Intrinsic::AnyHas`; issue #823, hir_encodings.md "Proxy and
//! Reflect"): one indirect call through slot 11 of the descriptor, `AnyHas (data, key: *string,
//! symbol: ptr) -> u8` (`symbol`: the well-known symbol tested, whose member's name `key` is, which
//! a record looks for among its symbol keys; null for any other key), present only when the program has such a test (`Boxing::any_has`). The
//! slot answers `HAS_NO`, `HAS_YES`, `HAS_SYMBOL` (a member a well-known symbol names, kept as
//! `[Symbol.iterator]`: there for the symbol, not for a string spelled so) or `HAS_UNSUPPORTED`
//! (a `TypeError`):
//!
//! - a proxy: its `has` trap (`Proxy[PROXY_HAS]`, std/lang/proxy/index.velt), or the target's answer;
//! - class instances and object types: their fields, methods and accessors, and what every
//!   object has from `Object.prototype` (an optional field of an object type by its presence
//!   flag, `a?: T | null`, or while it holds a value; a class declares every field it has);
//! - a standard library class: the JavaScript built-in it stands for (`Map.prototype`, a typed
//!   array's indexes; any_has_builtin.rs), not its implementation's private fields;
//! - a `Record<string, V>`: its keys, and what every object has from `Object.prototype` (unless
//!   `Object.create(null)` made it); one keyed by a union of literals: the names it lists;
//! - arrays and tuples: their indexes, `length` and `Array.prototype`; functions what
//!   `Function.prototype` has; a promise `Promise.prototype`;
//! - strings, numbers, booleans and symbols: Node's `TypeError` (the glue stops the program).

use velt_sema::hir::{self, DynMemberKind, TyId, TyKind};

use super::any::{TAG_NULL, TAG_NUMBER, TAG_STRING, TAG_UNDEFINED};
use super::any_glue::OBJECT_PROTO;
use super::any_has_builtin::{ARRAY_PROTO, FN_OWN_UNKNOWN, FN_PROTO_NAMES, PROMISE_PROTO};
use super::any_proxy::ProxyKey;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

pub(super) const SLOT_HAS: i128 = 11;

const HAS_NO: i128 = 0;
pub(super) const HAS_YES: i128 = 1;
pub(super) const HAS_UNSUPPORTED: i128 = 2;
/// The key no program can spell that a frozen object answers `true` for.
const FROZEN_ASKED: &str = "\u{FFFF}frozen";
/// What `Object.hasOwn` puts before a symbol's name to ask whether the object only inherits that
/// member (std/lang/hooks/any_sym.velt `INHERITED_ASKED`).
const INHERITED_ASKED: &str = "\u{FFFF}inherited:";
/// What the walk of a key list puts before a key to ask whether it is a method, which has no JSON
/// form (std/encoding/json/any.velt `METHOD_ASKED`).
const METHOD_ASKED: &str = "\u{FFFF}method:";
/// Has the low bit of `HAS_YES`, which a test for a symbol's key reads.
const HAS_SYMBOL: i128 = 3;

/// The answer for the member named `name`.
fn has_member(name: &str) -> i128 {
    match name.starts_with("[Symbol.") {
        true => HAS_SYMBOL,
        false => HAS_YES,
    }
}

/// Is `name` the name a symbol's member is kept under?
fn names_symbol(name: &str) -> bool {
    name.starts_with('\u{FFFF}') || name.starts_with("[Symbol.")
}

impl FnLower<'_, '_> {
    /// Has the object of type `ty` at `vp` its field `i`? `None` for one that is not optional.
    pub(super) fn optional_there(&mut self, vp: &Place, ty: TyId, i: u32) -> Option<Operand> {
        if let Some(slot) = self.cx.presence_slot(ty, i) {
            let mut flag = self.field_place(vp, ty, i);
            if let Some(Proj::Field(x)) = flag.proj.last_mut() {
                *x = slot;
            }
            return Some(self.rvalue_temp(Ty::Bool, Rvalue::Use(Operand::Copy(flag))));
        }
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        // Another optional field is there while it holds a value (any_has.rs).
        let fty = self.cx.member_ty(ty, i);
        let optional = self.cx.adt_def(d).fields[i as usize].optional;
        (optional && matches!(self.cx.kind(fty), TyKind::Option(..))).then(|| {
            let fp = self.field_place(vp, ty, i);
            self.option_is_some(&fp, fty)
        })
    }

    /// `AnyHas`: `k in o` with a string key, or an `any` key (a number names an element by its
    /// string). The key is evaluated before the object, as in JavaScript. `kind` says more of the
    /// key: a `bool` that a string there is one, not the name a symbol's member is kept under; a
    /// `symbol` that the key names its member.
    pub(super) fn any_has(
        &mut self,
        o: &hir::Expr,
        k: &hir::Expr,
        kind: Option<&hir::Expr>,
    ) -> Operand {
        self.cx.note_any_has();
        let kt = self.sub(k.ty);
        let kv = self.expr(k);
        if self.dead() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let kp = self.place_of(kv, kt);
        let symbol = kind.filter(|x| matches!(self.cx.kind(x.ty), TyKind::Symbol));
        let string = kind.is_some() && symbol.is_none();
        let symbol = match symbol {
            Some(s) => self.expr(s),
            None => cint(0, Ty::Ptr),
        };
        let held = self.any_receiver(o);
        if self.dead() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        self.held_has(held, (kp, kt), (symbol, string))
    }

    /// Has the object in the `any` at `o` the string key `k`?
    pub(super) fn any_has_key(&mut self, o: &Place, k: &hir::Expr) -> Operand {
        self.cx.note_any_has();
        let kt = self.sub(k.ty);
        let kv = self.expr(k);
        let kp = self.place_of(kv, kt);
        let part = |i| Operand::Copy(proj(o, Proj::Field(i)));
        self.held_has((part(0), part(1)), (kp, kt), (cint(0, Ty::Ptr), false))
    }

    /// [`Self::any_has`] of the value `data` with descriptor `desc`, for the key at `kp`.
    fn held_has(
        &mut self,
        (data, desc): (Operand, Operand),
        (kp, kt): (Place, TyId),
        (symbol, string): (Operand, bool),
    ) -> Operand {
        let ka = if self.cx.is_dynamic(kt) {
            // The key's string: a string as it is, a number formatted.
            let ks = self.temp(Ty::Agg(STR_AGG));
            let ksa = self.addr(Place::local(ks));
            let kslot = Place::local(self.temp(Ty::Ptr));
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
            self.assign(kslot.clone(), Rvalue::Use(kdata));
            self.goto(done);
            self.switch_to(n_bb);
            let num = self.any_key_number(&kp);
            self.float_text_into(num, Place::local(ks));
            self.assign(kslot.clone(), Rvalue::Use(ksa));
            self.goto(done);
            self.switch_to(bad);
            self.panic_msg(
                "TypeError: a key of this type is not supported through `any` yet (#924)",
            );
            self.terminate(Terminator::Unreachable);
            self.switch_to(done);
            Operand::Copy(kslot)
        } else {
            self.addr(kp)
        };
        self.any_in_nullish_check(&desc, &ka);
        let done = self.proxy_branch(
            velt_common::std_key!(proxy_has),
            &data,
            &desc,
            |lw, obj, pty, r| {
                let v = lw.proxy_has_direct((obj, pty, r), ka.clone());
                let res = Place::local(lw.temp(Ty::Bool));
                lw.assign(res.clone(), Rvalue::Use(v));
                res
            },
        );
        let args = vec![data, ka, symbol];
        let st = self.any_slot(desc, SLOT_HAS, args, vec![Ty::Ptr; 3]);
        let bad = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st.clone(), cint(HAS_UNSUPPORTED, Ty::U8)),
        );
        let (no, ok) = (self.new_block(), self.new_block());
        self.branch(bad, no, ok);
        self.switch_to(no);
        self.panic_msg("TypeError: `in` through `any` is not supported for this value yet (#823)");
        self.terminate(Terminator::Unreachable);
        self.switch_to(ok);
        let st = match string {
            true => st,
            // `HAS_YES` or `HAS_SYMBOL`.
            false => self.rvalue_temp(
                Ty::U8,
                Rvalue::Binary(BinOp::BitAnd, st, cint(HAS_YES, Ty::U8)),
            ),
        };
        let yes = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, st, cint(HAS_YES, Ty::U8)),
        );
        let Some((_, res)) = &done else {
            return yes;
        };
        let res = res.clone();
        self.assign(res.clone(), Rvalue::Use(yes));
        self.proxy_join(done);
        Operand::Copy(res)
    }

    /// Node's `TypeError: Cannot use 'in' operator to search for 'k' in undefined` (or `null`).
    fn any_in_nullish_check(&mut self, desc: &Operand, key: &Operand) {
        let tag = self.any_tag_of(desc.clone());
        let one = cint(TAG_NULL as i128, Ty::U64);
        let nil = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag.clone(), one));
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(nil, bad, ok);
        self.switch_to(bad);
        let undef = cint(TAG_UNDEFINED as i128, Ty::U64);
        let is_undef = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef));
        let (u, n) = (self.new_block(), self.new_block());
        self.branch(is_undef, u, n);
        for (b, word) in [(u, "undefined"), (n, "null")] {
            self.switch_to(b);
            self.in_type_error(key, |lw, bp| lw.push_text(bp, word));
        }
        self.switch_to(ok);
    }

    /// The body of the `has` slot (module docs) for `ty`.
    pub(super) fn any_has_glue(
        &mut self,
        (data, key, symbol): (vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        self.push_scope(super::ScopeKind::Block);
        self.any_has_body((data, key, symbol), ty);
        self.scopes.pop();
    }

    fn any_has_body(
        &mut self,
        (data, key, symbol): (vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        if self.is_proxy(ty) {
            return self.proxy_has_body(data, key, ty);
        }
        if self.prelude_record(ty).is_some() {
            self.any_has_record_symbol(data, symbol, ty);
            return self.any_has_record(data, key, ty);
        }
        self.class_static_in(data, key, ty, HAS_YES);
        if self.fn_props(ty) {
            return self.fn_prop_has(data, key, ty, HAS_YES, HAS_NO);
        }
        if let Some((d, _)) = self.plain_adt(ty) {
            self.any_subclass_dispatch(Glue::AnyHas, ty, d, &[data, key, symbol]);
            return self.any_has_adt(data, key, ty, d);
        }
        match self.cx.kind(ty) {
            TyKind::Array(_) => {
                let vp = self.any_value_place(data, ty);
                let arr = self.content(&vp, ty);
                let n = Operand::Copy(proj(&arr, Proj::Field(1)));
                let n = self.rvalue_temp(Ty::U64, Rvalue::Cast(n, Ty::U64));
                // `length` first: the common test costs one comparison.
                self.has_known(key, &["length"]);
                self.has_index_key(key, n, HAS_YES, HAS_NO);
                self.has_known(key, ARRAY_PROTO);
                self.has_known(key, &OBJECT_PROTO);
                self.has_frozen_asked((data, key), ty);
                self.ret_status(HAS_NO);
            }
            TyKind::Tuple(es) => {
                self.has_known(key, &["length"]);
                self.has_index_key(key, cint(es.len() as i128, Ty::U64), HAS_YES, HAS_NO);
                self.has_known(key, ARRAY_PROTO);
                self.has_known(key, &OBJECT_PROTO);
                self.ret_status(HAS_NO);
            }
            TyKind::FnPtr { .. } | TyKind::Closure(_) => {
                self.has_known(key, FN_PROTO_NAMES);
                self.has_names(key, FN_OWN_UNKNOWN, HAS_UNSUPPORTED);
                self.has_known(key, &OBJECT_PROTO);
                self.ret_status(HAS_NO);
            }
            TyKind::Promise(..) => {
                self.has_known(key, PROMISE_PROTO);
                self.has_known(key, &OBJECT_PROTO);
                self.ret_status(HAS_NO);
            }
            TyKind::Str | TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Symbol => {
                self.has_primitive_error(data, key, ty)
            }
            _ => self.ret_status(HAS_UNSUPPORTED),
        }
    }

    /// `key in o` for a struct, class or object value: its fields, methods and accessors; for a
    /// standard library class, the JavaScript built-in it stands for (`Map.prototype`) instead
    /// of its implementation's private fields and members; and what every object has.
    fn any_has_adt(&mut self, data: vir::Local, key: vir::Local, ty: TyId, d: hir::DefId) {
        let builtin = self.class_builtin(d);
        let std_self = self.std_class(d);
        let std_prefix = if std_self {
            self.cx.adt_def(d).fields.len()
        } else {
            self.std_base_fields(d)
        };
        // A class declares its fields on every object, optional ones too (`undefined` until
        // set), as JavaScript's class fields do; not one it only declares
        // (`FieldDef::declared_only`), absent while `undefined`.
        let class = self.cx.adt_def(d).kind == hir::AdtKind::Class;
        let fields: Vec<(String, bool, bool)> = (self.cx.adt_def(d).fields.iter())
            .enumerate()
            .map(|(i, f)| {
                (
                    f.name.clone(),
                    ((f.optional || f.cell) && !class) || f.declared_only,
                    f.private && i < std_prefix,
                )
            })
            .collect();
        for (i, (name, optional, internal)) in fields.iter().enumerate() {
            if name.starts_with('#') || *internal {
                continue;
            }
            // An object literal's accessor stands for its property; the setter beside a getter
            // is no property of its own.
            let Some(prop) = self.field_prop(d, name) else {
                continue;
            };
            let next = self.on_key(key, &prop);
            match self.cx.presence_slot(ty, i as u32) {
                // An optional field that keeps "absent" apart: its presence flag.
                Some(slot) if *optional => {
                    let vp = self.any_value_place(data, ty);
                    let mut flag = self.field_place(&vp, ty, i as u32);
                    if let Some(Proj::Field(x)) = flag.proj.last_mut() {
                        *x = slot;
                    }
                    self.ret_present(Operand::Copy(flag), &prop);
                }
                // Another optional field is there while it holds a value, as `Object.keys`
                // lists it (it cannot tell "absent" from a present `undefined`).
                _ if *optional => {
                    let vp = self.any_value_place(data, ty);
                    let fp = self.field_place(&vp, ty, i as u32);
                    let fty = self.cx.member_ty(ty, i as u32);
                    // A class's declared field: by its rank (class_order.rs).
                    let class = self.class_present(&fp, ty, i as u32);
                    let present = if let Some(p) = class {
                        p
                    } else if self.cx.is_dynamic(fty) {
                        self.any_defined(&fp)
                    } else if matches!(self.cx.kind(fty), TyKind::Option(..)) {
                        self.option_is_some(&fp, fty)
                    } else {
                        cint(1, Ty::Bool)
                    };
                    self.ret_present(present, &prop);
                }
                _ => self.ret_status(has_member(&prop)),
            }
            self.switch_to(next);
        }
        for m in self.dyn_members_of(d) {
            if m.kind == DynMemberKind::ReadonlyField || fields.iter().any(|(n, ..)| *n == m.name) {
                continue;
            }
            // A standard library class's own members are its implementation: the built-in it
            // stands for answers, and the library's internal (`__`) names are no property.
            let std_owner = match self.cx.kind(m.owner) {
                TyKind::Adt(o, _) => self.std_class(o),
                _ => false,
            };
            if std_owner && (builtin.is_some() || m.name.starts_with("__")) {
                continue;
            }
            let next = self.on_key(key, &m.name);
            self.ret_status(has_member(&m.name));
            self.switch_to(next);
            self.has_inherited(key, &m.name);
            if m.kind == DynMemberKind::Method {
                self.has_method(key, &m.name);
            }
        }
        if let Some(b) = builtin {
            if let Some(len) = b.typed_len {
                let vp = self.any_value_place(data, ty);
                let n = self.field_place(&vp, ty, len);
                let n = self.rvalue_temp(Ty::U64, Rvalue::Cast(Operand::Copy(n), Ty::U64));
                self.has_index_key(key, n, HAS_YES, HAS_NO);
            }
            self.has_known(key, b.names);
            self.has_known(key, b.extra);
        }
        // A key the object has that its type lacks (extra_keys.rs).
        self.extras_has((data, key), ty, HAS_YES);
        // A property `defineProperty` added (any_added_props.rs).
        if self.added_props() {
            self.added_has(data, key, HAS_YES);
        }
        self.has_known(key, &OBJECT_PROTO);
        self.has_frozen_asked((data, key), ty);
        self.ret_status(HAS_NO)
    }

    /// The answer to std's question whether the object or array is frozen (proxy_delete.velt,
    /// added_props.velt), when `key` is that; on in a new block otherwise.
    fn has_frozen_asked(&mut self, (data, key): (vir::Local, vir::Local), ty: TyId) {
        let vp = self.any_value_place(data, ty);
        if let Some(frozen) = self.frozen_test(&vp, ty) {
            let next = self.on_key(key, FROZEN_ASKED);
            self.ret_present(frozen, "");
            self.switch_to(next);
        }
    }

    /// The answer for each of `names` when `key` is it; on in a new block if it is none.
    pub(super) fn has_known(&mut self, key: vir::Local, names: &[&str]) {
        for name in names {
            self.has_names(key, &[name], has_member(name));
            self.has_inherited(key, name);
            self.has_method(key, name);
        }
    }

    /// The answer to `METHOD_ASKED` of the method `name`, in a program that gives `JSON.stringify` a
    /// key list; on in a new block for any other key.
    fn has_method(&mut self, key: vir::Local, name: &str) {
        if self.cx.std_used("jsonKeyList") {
            self.has_names(key, &[&format!("{METHOD_ASKED}{name}")], HAS_YES);
        }
    }

    /// The answer to `INHERITED_ASKED` of the member `name`, a symbol's that every object of the type
    /// has from its prototype, in a program that asks; on in a new block for any other key.
    fn has_inherited(&mut self, key: vir::Local, name: &str) {
        if names_symbol(name) && self.cx.std_used("inheritedAsked") {
            self.has_names(key, &[&format!("{INHERITED_ASKED}{name}")], HAS_YES);
        }
    }

    /// The answer for the optional member `name`, there while the boolean `present` holds.
    fn ret_present(&mut self, present: Operand, name: &str) {
        let mut st = self.rvalue_temp(Ty::U8, Rvalue::Cast(present, Ty::U8));
        let there = has_member(name);
        if there != HAS_YES {
            st = self.rvalue_temp(Ty::U8, Rvalue::Binary(BinOp::Mul, st, cint(there, Ty::U8)));
        }
        self.terminate(Terminator::Return(st));
    }

    /// `s in r` for a `Record<string, V>` when `symbol` holds a symbol: whether it has that symbol
    /// key (std's `recordSymbolIn`; none where the program has no symbol keys). On in a new block
    /// for any other key.
    fn any_has_record_symbol(&mut self, data: vir::Local, symbol: vir::Local, ty: TyId) {
        let Some((k, v)) = self.prelude_record(ty) else {
            super::ice("record")
        };
        if !matches!(self.cx.kind(k), TyKind::Str) {
            return;
        }
        let s = Operand::Copy(Place::local(symbol));
        let none = cint(0, Ty::Ptr);
        let named = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, s.clone(), none));
        let (sym, next) = (self.new_block(), self.new_block());
        self.branch(named, sym, next);
        self.switch_to(sym);
        let hook =
            &velt_common::std_hooks::HOOKS[velt_common::std_hooks::hook_index::record_symbol_in];
        if self.cx.std_hook_if_loaded(hook.qualified()).is_none() {
            self.ret_status(HAS_NO);
        } else {
            let this = self.any_this(data, ty);
            let r = ty::Record::arg(this);
            let v = hooks::record_symbol_in(self, [v], r, ty::Symbol::arg(s))
                .emit(self)
                .op();
            let st = self.rvalue_temp(Ty::U8, Rvalue::Cast(v, Ty::U8));
            self.terminate(Terminator::Return(st));
        }
        self.switch_to(next);
    }

    /// `key in r` for a `Record<string, V>`: its `[RECORD_IN_ANY]` (its entries, and what it inherits
    /// from `Object.prototype` unless `Object.create(null)` made it).
    fn any_has_record(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        let (k, _) = self
            .prelude_record(ty)
            .unwrap_or_else(|| super::ice("record"));
        let has = self.plain_adt(ty).and_then(|(d, _)| {
            self.dyn_members_of(d).into_iter().find(|m| {
                m.name == velt_common::std_key!(record_in_any) && m.kind == DynMemberKind::Method
            })
        });
        if !matches!(self.cx.kind(k), TyKind::Str) {
            return self.any_has_named(data, key, ty);
        }
        let Some(r) = has.and_then(|m| self.ready(ty, &m)) else {
            return self.ret_status(HAS_UNSUPPORTED);
        };
        // `Object.hasOwn` asking for a property `defineProperty` defined (`OWN_ASKED`).
        if let Some((v, plain)) = self.record_defined(data, ty) {
            let this = ty::Record::arg(self.any_this(data, ty));
            let name = ty::Str::arg(Operand::Copy(Place::local(key)));
            let own = hooks::record_defined_own(self, [v], this, name)
                .emit(self)
                .op();
            let yes = self.new_block();
            self.branch(own, yes, plain);
            self.switch_to(yes);
            self.ret_status(HAS_YES);
            self.switch_to(plain);
        }
        let kvt = self.cx.ty(k);
        let kp = self.deref_param(key, k);
        let ks = self.share_value(Operand::Copy(kp), k);
        let kslot = Place::local(self.copy_to_temp(ks, kvt));
        let this = self.any_this(data, ty);
        // Its `bool` as the answer, not boxed as an `any` and unboxed again: a program whose
        // only `bool` in an `any` was this one gets no `bool` glue.
        let v = self.invoke_ready(&r, this, vec![(kslot, k)]);
        let st = self.rvalue_temp(Ty::U8, Rvalue::Cast(v, Ty::U8));
        self.terminate(Terminator::Return(st));
    }

    /// `key in r` for a record whose keys are not any string (`Record<"a" | "b", V>`), so that `key`
    /// may be none of their type: whether it is among their names, which are few.
    fn any_has_named(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        self.has_known(key, &OBJECT_PROTO);
        let Some((names, sa)) = self.record_names(data, ty) else {
            return self.ret_status(HAS_UNSUPPORTED);
        };
        let svt = self.cx.ty(sa);
        let np = Place::local(self.copy_to_temp(names, svt));
        let arr = self.content(&np, sa);
        let n = Operand::Copy(proj(&arr, Proj::Field(1)));
        let n = self.rvalue_temp(Ty::U64, Rvalue::Cast(n, Ty::U64));
        let (k, found) = (self.temp(Ty::U64), self.temp(Ty::U8));
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(found), Rvalue::Use(cint(HAS_NO, Ty::U8)));
        let str_ = self.cx.str_ty();
        self.count_loop(k, n, |lw, kv| {
            let name = lw.elem_place(&arr, kv, str_);
            let name = lw.addr(name);
            let same = lw.str_eq(name, Operand::Copy(Place::local(key)));
            let same = lw.rvalue_temp(Ty::U8, Rvalue::Cast(same, Ty::U8));
            let seen = Operand::Copy(Place::local(found));
            lw.assign(
                Place::local(found),
                Rvalue::Binary(BinOp::BitOr, seen, same),
            );
        });
        self.drop_glue(np, sa);
        self.terminate(Terminator::Return(Operand::Copy(Place::local(found))));
    }

    /// Return the boolean the `any` at `out` holds as the slot's answer.
    pub(super) fn has_result(&mut self, out: &Place) {
        let any = self.cx.any_ty();
        let b = self.cx.intern(TyKind::Bool);
        let v = self.any_unbox(out, any, b);
        let st = self.rvalue_temp(Ty::U8, Rvalue::Cast(v, Ty::U8));
        self.terminate(Terminator::Return(st));
    }

    /// The `has` slot of a proxy: `[PROXY_HAS](key)`.
    fn proxy_has_body(&mut self, data: vir::Local, key: vir::Local, ty: TyId) {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = Place::local(self.temp(avt));
        let k = self.proxy_key(ProxyKey::Str(key));
        if !self.proxy_invoke(
            velt_common::std_key!(proxy_has),
            data,
            ty,
            vec![(k, any)],
            &out,
        ) {
            return self.ret_status(HAS_UNSUPPORTED);
        }
        self.has_result(&out);
    }
}
