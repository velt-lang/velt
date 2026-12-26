//! `k in o` with a string key (https://veltlang.com/docs/reference/types/ "The `in` operator"). A literal key
//! (`"a" in o`) is answered from `o`'s type while compiling, like a symbol key
//! (`symbol_keys.rs`): a declared member is always there, an optional one is tested at run
//! time, and the members every object inherits from `Object.prototype` (`"toString"`) are
//! always there. A record (`Record<string, V>`) is a dictionary: its keys are tested at run
//! time (`r[RECORD_HAS](k)`), so a deleted key is gone, as in JavaScript. A key known only at run
//! time works on such a record, and on the program's classes, object types and interfaces,
//! whose values have fixed fields: it is matched on their names (in_member_keys.rs). A key typed
//! `any` works on such a record only (in_any_key.rs). Elsewhere
//! (std's types, a type parameter) it is an error.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::any::Dynamic;
use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::symbols::Presence;
use crate::units::asked::Question;

/// The members of `Object.prototype`, which `k in o` finds on every object (Node 22).
pub(super) const OBJECT_PROTOTYPE: [&str; 12] = [
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
    "__proto__",
    "constructor",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
];

/// The key `k in o` tests, known while compiling.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum InKey {
    /// A symbol constant or a well-known symbol: the member name it stands for.
    Symbol(String),
    /// A string literal.
    Str(String),
}

impl InKey {
    /// The member name the key stands for.
    pub(crate) fn name(&self) -> &str {
        match self {
            InKey::Symbol(k) | InKey::Str(k) => k,
        }
    }
}

/// What a key known only at run time may be, from its type (later ones win in a union).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum KeyKind {
    /// A string (`string`, string literals).
    Str,
    /// A number, or a string or a number: tested as `String(k)`.
    Converted,
    /// A symbol, or it may be one.
    Symbol,
    /// A type parameter, or it may be one.
    Param,
    /// An `any`: what it holds, converted as JavaScript converts a property key.
    Any,
    /// Neither a string, a number nor a symbol (TypeScript's TS2322).
    Other,
}

impl FnCx<'_, '_> {
    /// The key the left operand of `in` names, if known while compiling: a symbol key or a
    /// string literal (parenthesized or not).
    pub(crate) fn in_key_of(&mut self, e: &ast::Expr) -> Option<InKey> {
        match &e.kind {
            ast::ExprKind::Lit(ast::Lit::Str(s)) => Some(InKey::Str(s.clone())),
            ast::ExprKind::Paren(inner) => self.in_key_of(inner),
            _ => self.symbol_key_of(e).map(InKey::Symbol),
        }
    }

    /// Whether a (non-null) value of type `t` has member `key`, as `key in o` tests it:
    /// [`Presence::Entry`] for a record's entry. `None` when Velt cannot tell: reported at `at`
    /// if `report`.
    pub(crate) fn in_presence(
        &mut self,
        t: TyId,
        key: &InKey,
        at: Span,
        report: bool,
    ) -> Option<Presence> {
        let name = match key {
            InKey::Symbol(k) => return self.symbol_presence(t, k, at, report),
            InKey::Str(k) => k.as_str(),
        };
        // A string never names a symbol-keyed member; a record may have a key of its own so.
        if crate::property_order::symbol_key(name).is_some() && self.record_args(t).is_none() {
            return Some(Presence::No);
        }
        if OBJECT_PROTOTYPE.contains(&name) {
            // A record may be one of a proxy, whose `has` trap answers for these too.
            let proxied = self.uses_proxy()
                && (self.record_args(t)).is_some_and(|(k, _)| k == self.cx.ty.str_);
            return Some(match proxied {
                true => Presence::Entry,
                false => Presence::Yes,
            });
        }
        if let Some((k, _)) = self.record_args(t) {
            return match self.record_keys(k) {
                Some(keys) => Some(match keys.iter().any(|s| s == name) {
                    true => Presence::Yes,
                    false => Presence::No,
                }),
                None if k == self.cx.ty.str_ => Some(Presence::Entry),
                None => {
                    if report {
                        self.cx.error(
                            Diagnostic::error(
                                format!("cannot tell whether a `{}` has \"{name}\"", self.cx.display(t)),
                                at,
                            )
                            .with_note("its key type is a type parameter; test the key where the record's key type is known"),
                        );
                    }
                    None
                }
            };
        }
        // A function value has `length` and `name` of its own and `Function.prototype`'s
        // members (#2655). Other keys are asked of the value: a function may have gained fields
        // that its type doesn't show (`Object.assign(fn, { tag })` passed as a `() => R`,
        // `fn_keys`).
        let fn_member = matches!(
            name,
            "length" | "name" | "call" | "apply" | "bind" | "arguments" | "caller"
        );
        if self.is_function_value(t) {
            if fn_member {
                return Some(Presence::Yes);
            }
            if self.any_ty().is_some() {
                return Some(Presence::Entry);
            }
        }
        let declared = match self.program_valued_iface_of(t) {
            Some(d) => self.cx.iface_declared_presence(d, name),
            None => self.cx.declared_presence(t, name),
        };
        // The object may lack an optional member, or hold `undefined` in it.
        if matches!(declared, Some(Presence::Optional(_))) && self.keys_of_object(t) {
            return Some(Presence::Entry);
        }
        if declared.is_none() && report {
            self.cx.error(
                Diagnostic::error(
                    format!("cannot tell whether a `{}` has \"{name}\"", self.cx.display(t)),
                    at,
                )
                .with_note("`in` with a string key is supported on object types, classes, interfaces and `Record`s; built-in and standard library values are not supported yet"),
            );
        }
        declared
    }

    /// Is `t` an interface whose optional members the object is asked for
    /// (`field_inference::any_partial_converted`)?
    pub(super) fn keys_of_object(&mut self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Dyn(..))
            && self.cx.dynamic(t).is_none()
            && crate::field_inference::any_partial_converted(self.cx)
            && self.any_ty().is_some()
    }

    /// Facts of `KEY in x` / `"k" in x` on a union local: the members that may have the member
    /// when true (an optional one or a record's entry may), the members that may lack it when
    /// false.
    pub(in crate::body) fn key_in_facts(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
    ) -> (
        Vec<crate::body::narrow::Fact>,
        Vec<crate::body::narrow::Fact>,
    ) {
        use crate::symbols::Presence;
        if let Some(k) = self.constant_key(lhs) {
            if let Some(fact) = self.object_key_fact(&k, rhs) {
                return (vec![fact], vec![]);
            }
        }
        let Some(key) = self.in_key_of(lhs) else {
            return (vec![], vec![]);
        };
        // A `U | null` local too, once a test proved it not null (`if (x === null) return;`).
        let Some((l, nullable, u)) = self.local_with_members(rhs) else {
            return (vec![], vec![]);
        };
        let Some(members) = self
            .cx
            .union_members(u)
            .filter(|_| !nullable || self.is_narrowed(l))
        else {
            return (vec![], vec![]);
        };
        if self.guard_left_one(l) {
            return (vec![], vec![]);
        }
        let (mut yes, mut no) = (vec![], vec![]);
        for (i, m) in members.into_iter().enumerate() {
            // A value whose class is known only at run time may have it (`in_test`).
            let (p, held) = match self.in_test(m, &key, lhs.span, false) {
                Some((p, held)) => (Some(p), !held.is_empty()),
                None => (None, false),
            };
            if p != Some(Presence::No) || held {
                yes.push(i as u32);
            }
            if p != Some(Presence::Yes) {
                no.push(i as u32);
            }
        }
        (
            vec![crate::body::narrow::Fact::Members(l, yes)],
            vec![crate::body::narrow::Fact::Members(l, no)],
        )
    }

    /// [`Self::key_presence`] for a symbol key, reported at `at` when unknown (if `report`).
    fn symbol_presence(&mut self, t: TyId, key: &str, at: Span, report: bool) -> Option<Presence> {
        if self.record_args(t).is_some() {
            // Records have string keys only.
            return Some(Presence::No);
        }
        let p = self.key_presence(t, key);
        if p.is_none() && report {
            let (shown, tn) = (self.cx.shown_name(key), self.cx.display(t));
            self.cx.error(
                Diagnostic::error(format!("cannot tell whether a `{tn}` has `{shown}`"), at)
                    .with_note("Velt knows the well-known symbols of built-in and standard library types only for `Symbol.iterator` and `Symbol.asyncIterator`"),
            );
        }
        p
    }

    /// [`Self::in_presence`], with the classes declaring the member whose instances the value
    /// may hold when its type lacks the member or has it optional (`held_declaring`): `k in o`
    /// tests the value's class for those at run time, as Node finds the member on them.
    pub(crate) fn in_test(
        &mut self,
        t: TyId,
        key: &InKey,
        at: Span,
        report: bool,
    ) -> Option<(Presence, Vec<DefId>)> {
        let p = self.in_presence(t, key, at, report)?;
        let held = match p {
            Presence::No | Presence::Optional(_) => self.held_declaring(t, key.name()),
            Presence::Yes | Presence::Entry => vec![],
        };
        if p == Presence::No {
            if let Some(other) = self.other_holder_declaring(t, key.name()) {
                if report {
                    let (tn, name) = (self.cx.display(t), key.name());
                    self.cx.error(
                        Diagnostic::error(
                            format!("cannot tell whether a `{tn}` has \"{name}\" while compiling: it may hold a `{other}`, which declares it"),
                            at,
                        )
                        .with_note(format!("`{other}` implements the interface and is not a class, so its values cannot be told apart at run time; declare \"{name}\" in the interface (optional: `{name}?: T`)")),
                    );
                }
                return None;
            }
        }
        Some((p, held))
    }

    /// A type of the program that is not a class, implements interface type `t` and declares
    /// member `name` (its name): an interface value may hold one, and only classes can be
    /// told apart at run time. An interface extending `t`'s that declares the member is one
    /// too: an object made as it (`const b: Both = { … }`, `Both extends Named, Sided`) is held
    /// by a `Named` value, and `"sides" in v` is true for it in Node.
    fn other_holder_declaring(&mut self, t: TyId, name: &str) -> Option<String> {
        let TyKind::Dyn(i, _) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        for d in self.cx.types_asked(Question::Implementers(i)) {
            if let Some(x) = self.cx.iface(d) {
                if d == i || self.cx.scopes[x.module].is_std {
                    continue;
                }
                let declared = (x.fields.iter()).any(|f| f.name == name)
                    || (x.methods.iter()).any(|m| m.name == name);
                let shown = x.name.clone();
                // An interface the program makes no value of holds nothing (`crate::never_made`).
                if declared && self.cx.iface_extends_def(d, i, 0) && !self.cx.never_made(d) {
                    return Some(shown);
                }
                continue;
            }
            let Some(a) = self.cx.adt(d) else { continue };
            if a.kind == AdtKind::Class || self.cx.scopes[a.module].is_std {
                continue;
            }
            let (declared, shown) = (
                crate::symbols::has_instance_member(&a.fields, &a.methods, name),
                a.name.clone(),
            );
            if declared && self.implements(d, i) {
                return Some(shown);
            }
        }
        None
    }

    /// The classes of the program declaring (or inheriting) member `name` whose instances a
    /// value of type `t` may hold: subclasses of a class, or classes an interface value may
    /// hold (TypeScript-compiled classes define every field, an optional one too).
    fn held_declaring(&mut self, t: TyId, name: &str) -> Vec<DefId> {
        let classes: Vec<DefId> = match self.cx.ty.kind(t).clone() {
            TyKind::Adt(..) => self.class_subclasses(t).unwrap_or_default(),
            TyKind::Dyn(i, _) => {
                let user_classes: Vec<DefId> =
                    (self.cx.types_asked(Question::Implementers(i)).into_iter())
                        .filter(|&d| {
                            self.cx.adt(d).is_some_and(|a| {
                                a.kind == AdtKind::Class && !self.cx.scopes[a.module].is_std
                            })
                        })
                        .collect();
                user_classes
                    .into_iter()
                    .filter(|&d| self.holds_class(d, i))
                    .collect()
            }
            _ => vec![],
        };
        classes
            .into_iter()
            .filter(|&d| declares(self.cx, d, name))
            .collect()
    }

    /// What the type of a key known only at run time is assignable to: a union is judged by
    /// its members (`"a" | "b"`, a `keyof` type, `string | number`), an enum by its values (a
    /// string enum is a string, a numeric one a number).
    fn run_time_key(&mut self, t: TyId) -> KeyKind {
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        let mut kind = KeyKind::Str;
        for m in members {
            let k = match self.cx.typeof_tag(m) {
                "string" => KeyKind::Str,
                "number" => KeyKind::Converted,
                "symbol" => KeyKind::Symbol,
                _ if self.is_string_enum(m) => KeyKind::Str,
                _ if self.is_c_like_enum(m) => KeyKind::Converted,
                _ if matches!(self.cx.ty.kind(m), TyKind::Param(_)) => KeyKind::Param,
                _ if self.cx.dynamic(m) == Some(Dynamic::Any) => KeyKind::Any,
                _ => return KeyKind::Other,
            };
            kind = kind.max(k);
        }
        kind
    }

    /// `k in o` where `k` is known only at run time: on a `Record<string, V>`,
    /// `recordIn(k, o)` (std/prelude/record.velt; a key that may be a number as `String(k)`,
    /// as JavaScript converts it; one typed `any` in in_any_key.rs); on a prototype (`k in Object.prototype`), `prototypeIn(k, o)`;
    /// elsewhere an error.
    pub(crate) fn dynamic_key_in(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let key_ty = self.trial_expr(lhs).ty;
        let target = self.trial_expr(rhs).ty;
        let kind = self.run_time_key(key_ty);
        let open = self
            .record_args(target)
            .is_some_and(|(k, _)| k == self.cx.ty.str_);
        if open && kind == KeyKind::Any {
            return self.any_key_in(lhs, rhs, span);
        }
        let proto = self.cx.prelude_adt("ObjectPrototype");
        if kind == KeyKind::Str
            && matches!(self.cx.ty.kind(target), TyKind::Adt(d, _) if Some(*d) == proto)
        {
            // `k in Object.prototype` (a proxy's `get` trap telling protocol keys apart).
            let (k, proto) = (
                ty::Str::of(lhs.clone()),
                ty::ObjectPrototype::of(rhs.clone()),
            );
            return hooks::prototype_in(k, proto).check(self, span);
        }
        // A symbol or `string | symbol` key: the symbol table too (std/prelude/record.velt).
        let symbolic = kind == KeyKind::Symbol && self.symbolic_key_type(key_ty);
        // `PropertyKey` (`string | number | symbol`): through `__propertyKey(k)`.
        let numbered = kind == KeyKind::Symbol && !symbolic && self.number_property_key(key_ty);
        let accessors = self.cx.defines_accessors() && kind == KeyKind::Str;
        if open
            && (symbolic || numbered || accessors)
            && self.has_record_method(velt_common::std_key!(record_in_keyed))
        {
            // `r[RECORD_IN_KEYED](k)` (velt/lang/record/symbols). The record is evaluated before the key,
            // which only a key and a record that both have effects could tell apart.
            if numbered {
                // The key first, as JavaScript evaluates it, then the record.
                let kh = self.expr(lhs, None, Want::Borrow);
                let kh = self.property_key_of(kh);
                return self.with_temp("<key>", kh, lhs.span, span, |cx, k| {
                    let obj = cx.expr(rhs, None, Want::Borrow);
                    cx.record_call(
                        obj,
                        velt_common::std_key!(record_in_keyed),
                        std::slice::from_ref(k),
                        span,
                    )
                });
            }
            let obj = self.expr(rhs, None, Want::Borrow);
            return self.record_call(
                obj,
                velt_common::std_key!(record_in_keyed),
                std::slice::from_ref(lhs),
                span,
            );
        }
        // On the program's classes, object types and interfaces: the key matched on the names
        // their values may have (in_member_keys.rs).
        let key_kind = matches!(kind, KeyKind::Str | KeyKind::Converted);
        if key_kind && self.record_args(target).is_none() {
            // A key of another type than `string` (a string enum, a union of literals) is compared
            // as the string it is.
            let converted = kind == KeyKind::Converted || key_ty != self.cx.ty.str_;
            if let Some(e) = self.member_key_in(lhs, rhs, target, converted, span) {
                return e;
            }
        }
        if !open || !matches!(kind, KeyKind::Str | KeyKind::Converted) {
            let k = self.expr(lhs, None, Want::Borrow);
            let o = self.expr(rhs, None, Want::Borrow);
            // A key or an object that never gives a value: evaluated, and the test never made.
            if self.cx.ty.is_bottom(k.ty) {
                return self.bottom_operand(vec![], k, span);
            }
            if self.cx.ty.is_bottom(o.ty) {
                return self.bottom_operand(vec![k], o, span);
            }
            // Under a condition that is `false` while compiling, a key Velt can't test is no
            // error (a key of the wrong type still is): the test never runs (`dead_code.rs`).
            if self.in_dead_code() && kind != KeyKind::Other {
                return self.bool_lit_at(false, span);
            }
            if !self.cx.ty.is_bottom(target) {
                let msg = match kind {
                    KeyKind::Other => format!(
                        "the left operand of `in` must be a string, a number or a symbol, found `{}` (TypeScript's TS2322)",
                        self.cx.display(k.ty)
                    ),
                    KeyKind::Param if open => format!(
                        "`in` with a key whose type is the type parameter `{}` is not supported; give the key the type `string`",
                        self.cx.display(k.ty)
                    ),
                    _ => format!(
                        "`in` with a key known only at run time is not supported on `{}`",
                        self.cx.display(target)
                    ),
                };
                self.cx.error(
                    Diagnostic::error(msg, lhs.span)
                        .with_note("Velt objects have fixed fields, so `in` tests a key known while compiling: a string literal (`\"a\" in o`), a symbol constant, or a private name (`#x in o`); keys known only at run time need a `Record<string, V>` or a `Map`"),
                );
            }
            return self.error_expr(span);
        }
        let syn = Synth::new(span, self.f.locals.len());
        let key = match kind {
            KeyKind::Converted => syn.call(syn.name("String"), vec![lhs.clone()]),
            _ => lhs.clone(),
        };
        let test = self.record_in_call(key, rhs, syn.at);
        self.expr(&test, None, Want::Move)
    }

    /// `key in r` of a record with string keys and the string `key`.
    pub(super) fn record_in_call(
        &mut self,
        key: ast::Expr,
        r: &ast::Expr,
        span: Span,
    ) -> ast::Expr {
        if let Some(call) = self.record_trap_in(&key, r, span) {
            return call;
        }
        // A record made by `Object.create(null)` inherits nothing (`hir::Program::null_proto_records`).
        let (key, r) = (ty::Str::of(key), ty::Record::of(r.clone()));
        match self.cx.has_null_prototypes() {
            true => hooks::record_in_maybe_null_proto(vec![], key, r),
            false => hooks::record_in(vec![], key, r),
        }
        .ast(span)
    }
}

/// Does class `d` declare (or inherit) a field, method or accessor named `name`?
fn declares(cx: &crate::ctx::Ctx, d: DefId, name: &str) -> bool {
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(a) = cur.and_then(|c| cx.adt(c)) else {
            return false;
        };
        if crate::symbols::has_instance_member(&a.fields, &a.methods, name) {
            return true;
        }
        cur = a.base.and_then(|b| match cx.ty.kind(b) {
            TyKind::Adt(bd, _) => Some(*bd),
            _ => None,
        });
    }
    false
}
