//! Which methods of a live class or struct are live with it ([`super`]; #3580). Lowering
//! (`velt_vir` `lower/`) builds a method of a class whose values live code has in these ways
//! only, so these methods are live with the class:
//!
//! - its table (`glue/vtable.rs` `class_entries`): every method with a slot in `vtable`
//!   (one overridden somewhere), whichever slot a call names, once it has a table;
//! - its constructor, which runs the base classes' (and the default-filling bodies of
//!   `virtual_defaults`, which have no name of their own);
//! - glue that calls a method by its name or key: `toJSON` and `[INSPECT]()` (`hooks.rs`,
//!   `glue/format.rs`, `any_reflect.rs`), `toString` where a text conversion has a value of the
//!   class ([`note_texts`]), `clone` (`transfer.rs`
//!   `own_clone`), `[Symbol.dispose]()` (drop glue), and std's methods keyed by a symbol, which
//!   lowering calls by key (`json.rs` `class_method`, `proxy_invoke`, `json_value_call`), those a loop
//!   through `any` calls ([`BEHIND_ANY`]) in a program with a live `any`;
//!   [`BY_NAME`] adds the names sema's own desugarings call (the iteration and thenable
//!   protocols, `valueOf`, `compareTo`);
//! - getters and setters, which glue reads by name (forwarders of interfaces, absent fields,
//!   reflection), but an error's `cause` only in a program that names one, a setter of
//!   std's that takes an `any` only in one with a live `any`, and a getter of std's only in one
//!   with a live `any` or that writes its name ([`unnamed_getter`]);
//! - the methods of an implementation (`Callee::Dyn`, `ParamMethod`, the tables of interface
//!   values): live by [`super::impls::live_impls`] once the interface is, and kept here as well;
//! - what sema makes for the class (adapters, the members `any` reads, forwarders), which has a
//!   name no code writes;
//! - the member slots of the `any` tables (`any_glue.rs`, `Program::dyn_members`): every
//!   method and accessor of every class, by name, once the program reads, calls or writes a
//!   member of an `any` (or makes an object literal with accessors). Then every method of a
//!   live class is live, as every one was before #3580.
//!
//! Every other method, a method or static method with a plain name, is live only where live
//! code names it (a call, a function value: [`super::walk`]), a base class's included when
//! called on a subclass's value (sema names the base's method). `VELT_LIVE_ALL_METHODS=1`
//! makes every method of a live class live, the rule before #3580.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{loaded_for, mark};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{DefId, TyId, TyKind};
use crate::hooks;

/// The methods and constructors of every class and struct, by owner. In the app's stage of a
/// check by units, std's come from its unit's summary (reading each of its definitions would
/// decode every one), the app's definitions added after them.
fn methods<'a>(cx: &'a mut Ctx) -> &'a FxHashMap<DefId, Vec<DefId>> {
    if cx.lazy.live.methods.is_none() {
        let by = match cx.units_stage {
            crate::units::Stage::App => {
                let mut by = cx.unit_sums.methods_by_owner.clone();
                add_methods(cx, &mut by, cx.unit_base as usize);
                by
            }
            _ => by_owner(cx, 0),
        };
        cx.lazy.live.methods = Some(by);
    }
    cx.lazy
        .live
        .methods
        .as_ref()
        .expect("ICE: methods by owner")
}

/// The methods and constructors of the definitions from `from` on, by owner, in definition order
/// (std's, for its unit's summary: `units::finish_std`).
pub(crate) fn by_owner(cx: &Ctx, from: usize) -> FxHashMap<DefId, Vec<DefId>> {
    let mut by = FxHashMap::default();
    add_methods(cx, &mut by, from);
    by
}

/// Add the methods and constructors of the definitions from `from` on to `by`, by owner, in
/// definition order.
fn add_methods(cx: &Ctx, by: &mut FxHashMap<DefId, Vec<DefId>>, from: usize) {
    for i in from..cx.info.len() {
        if let DefInfo::Fn(f) = &cx.info[i] {
            if let Some(o) = f.owner {
                by.entry(o).or_default().push(DefId(i as u32));
            }
        }
    }
}

/// The plain names lowering's glue or sema's desugarings call on a class value by name: the
/// `toJSON` hook, the clone glue's `clone`, `valueOf` (`any_prim.rs`), the iteration protocol
/// (`for_iter.rs`, generators), the thenable protocol (`await_value.rs`), `Comparable`'s
/// `compareTo` (velt_vir `ops.rs`), and velt/math's `BigInt`'s `hashKey` and `compareToInt`
/// (velt_vir `bigint_eq.rs`: a bigint's hash as a key, its truthiness), and the prelude `Map`'s
/// `rehashCopied`, which the clone glue calls on a copy (velt_vir `glue/clone.rs`). The
/// `toString` hook has a rule of its own ([`note_texts`]).
const BY_NAME: &[&str] = &[
    "toJSON",
    "valueOf",
    "clone",
    "next",
    "return",
    "throw",
    "then",
    "catch",
    "finally",
    "compareTo",
    "hashKey",
    "compareToInt",
    "rehashCopied",
];

/// The keys of std's methods that only std's code for a value held as `any` calls: what a loop
/// through `any` walks a `Map`, a `Set` or an iterator by (std/lang/hooks/any_walk.velt). They give an
/// `any` themselves, so in a program without one they would bring in all of that code.
const BEHIND_ANY: [&str; 4] = [
    velt_common::std_key!(map_walk),
    velt_common::std_key!(set_walk),
    velt_common::std_key!(any_next),
    velt_common::std_key!(any_value),
];

/// Has live code an `any` (`unknown`, `object`, `Function`)?
fn any_live(cx: &Ctx) -> bool {
    cx.lazy.live.kinds & super::DYNAMIC != 0
}

/// The methods (and constructors) of class or struct `d` that are live with it (module docs).
pub(super) fn with_class(cx: &mut Ctx, d: DefId) -> Vec<DefId> {
    let ms = methods(cx).get(&d).cloned().unwrap_or_default();
    if cx.lazy.live.all_methods {
        return ms;
    }
    note_impl_methods(cx);
    ms.into_iter().filter(|&m| !named_only(cx, d, m)).collect()
}

/// Is `m`, a method of live class or struct `owner` made after the walk began, live with it?
pub(super) fn live_with(cx: &mut Ctx, owner: DefId, m: DefId) -> bool {
    if cx.lazy.live.all_methods {
        return true;
    }
    note_impl_methods(cx);
    !named_only(cx, owner, m)
}

/// Make live the methods of the live classes that are live with them now and weren't: when
/// every method became live (a member of an `any` is read), an `any` did ([`BEHIND_ANY`]), an
/// implementation was added, or a module that writes more names was. (The last is a safeguard:
/// std's walk is over before a program's names are known, but what reads a getter by a name the
/// program writes, an implementation or an `any`, is new then too.)
pub(super) fn open_methods(cx: &mut Ctx) {
    if !cx.lazy.live.all_methods && every_method(cx) {
        cx.lazy.live.all_methods = true;
    }
    let (any, live) = (any_live(cx), &cx.lazy.live);
    let names = cx.units_walk.names.1.len();
    let now = (
        (cx.impls.len(), names),
        live.all_methods,
        live.texts_generic,
        any,
    );
    let last = cx.lazy.live.methods_opened;
    if last == Some(now) {
        return;
    }
    let names_alone =
        last.is_some_and(|l| (l.0 .0, l.1, l.2, l.3) == (now.0 .0, now.1, now.2, now.3));
    cx.lazy.live.methods_opened = Some(now);
    let adts: Vec<DefId> = cx.lazy.live.adts.iter().copied().collect();
    for d in adts {
        for m in with_class(cx, d) {
            let unseen = crate::std_known::unseen(cx, m);
            if !cx.lazy.live.live.contains(&m) && loaded_for(cx, m, Some(d)) && !unseen {
                debug_assert!(
                    !names_alone,
                    "ICE: live by a name alone: this needs a golden"
                );
                mark(cx, m);
            }
        }
    }
}

impl crate::body::lazy_std::Lazy {
    /// Has class `d` a subclass in this check?
    pub(crate) fn extended(&self, d: DefId) -> bool {
        self.subclasses.get(&d).is_some_and(|s| !s.is_empty())
    }

    /// Has the walk made every method of the live classes live?
    pub(crate) fn every_method_live(&self) -> bool {
        self.live.all_methods
    }
}

/// Is every method of a live class live: does lowering give the `any` tables their member
/// slots (`any::dyn_members`, which lists every class's), or does `VELT_LIVE_ALL_METHODS` ask?
pub(super) fn every_method(cx: &Ctx) -> bool {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ALL.get_or_init(|| std::env::var_os("VELT_LIVE_ALL_METHODS").is_some_and(|v| v != "0"))
        || cx.any.as_ref().is_some_and(|a| a.members)
        || crate::any::accessor_literals_dynamic(cx)
}

/// Noted (`Live::std_noted`) in a program that names a `cause`.
const CAUSE_NAMED: &str = "causeNamed";

/// Notes whether the program names a `cause`, as the walk's roots are found.
pub(super) fn note_cause(cx: &mut Ctx) {
    if crate::names_cause::names_cause(cx, 0) {
        cx.lazy.live.std_noted.insert(CAUSE_NAMED.to_string());
    }
    note_names(cx);
}

/// [`note_cause`] for the walk of a check by units, which a check takes up many times
/// (`live_units::units_live_set`): only the modules added since the last time are read.
pub(super) fn note_cause_again(cx: &mut Ctx) {
    let seen = std::mem::replace(&mut cx.units_walk.cause_seen.0, cx.modules.len());
    if !cx.units_walk.cause_seen.1 && crate::names_cause::names_cause(cx, seen) {
        cx.units_walk.cause_seen.1 = true;
    }
    note_names(cx);
    if cx.units_walk.cause_seen.1 {
        cx.lazy.live.std_noted.insert(CAUSE_NAMED.to_string());
    }
}

/// Adds the names of properties that the modules added since the last time write
/// ([`unnamed_getter`]): a class that is live already is opened again for them ([`open_methods`]).
fn note_names(cx: &mut Ctx) {
    let (seen, mut names) = std::mem::take(&mut cx.units_walk.names);
    crate::names_cause::note_names(cx, seen, &mut names);
    cx.units_walk.names = (cx.modules.len(), names);
}

/// Bring the methods of the implementations up to date ([`named_only`]).
fn note_impl_methods(cx: &mut Ctx) {
    let live = &mut cx.lazy.live;
    if live.impl_methods_of == cx.impls.len() {
        return;
    }
    live.impl_methods_of = cx.impls.len();
    live.impl_methods = (cx.impls.iter())
        .flat_map(|i| i.methods.iter().copied())
        .collect::<FxHashSet<DefId>>();
}

/// Is `m`, of class or struct `owner`, live only where live code names it: a method or static
/// method of `owner`'s own, with a plain name no glue calls, not in its table, and no
/// implementation's (module docs)? Anything else is live with the class.
fn named_only(cx: &Ctx, owner: DefId, m: DefId) -> bool {
    let Some(DefInfo::Fn(f)) = cx.info.get(m.0 as usize) else {
        return false;
    };
    if crate::names_cause::is_accessor(cx, owner, m) {
        // An error's `cause` in a program that names none (`crate::names_cause`): `unknown`
        // makes std's code for dynamic values live, in every program that throws.
        return !cx.lazy.live.std_noted.contains(CAUSE_NAMED)
            && !cx.vtable_of(owner).is_some_and(|v| v.contains(&m));
    }
    if f.is_getter {
        return unnamed_getter(cx, f, owner, m);
    }
    if !matches!(f.kind, FnKind::Method | FnKind::Static) || f.owner != Some(owner) {
        return false;
    }
    let Some(a) = cx.adt(owner) else {
        return false;
    };
    // The key a method is declared by is the last part of its name: a setter's (`set v`), a
    // symbol's (`[INSPECT]`) and what sema makes (`<toString>`, `<any v>`) are no plain name.
    let key = f.name.strip_prefix(a.qual_name.as_str());
    let Some(key) = key.and_then(|k| k.strip_prefix('.')) else {
        return false;
    };
    let text = key == hooks::TO_STRING;
    (plain_name(key) || !any_live(cx) && (BEHIND_ANY.contains(&key) || writes_any(cx, f, key)))
        && !BY_NAME.contains(&key)
        && !(text && (cx.lazy.live.texts_generic || is_error_class(cx, owner)))
        && a.methods.get(key).is_some_and(|r| r.def == m)
        // (With the slots the program's overrides gave a finished unit's class.)
        && !cx.vtable_of(owner).is_some_and(|v| v.contains(&m))
        && !cx.lazy.live.impl_methods.contains(&m)
}

/// Is getter `m` (`f`) of std's class `owner` read only where live code reads it: one whose name the
/// program doesn't write (`UnitsWalk::names`), in a program without a live `any`? What else reads a
/// getter goes by its name: through a value held as `any`, or as an interface or an object type
/// with a property of that name, which the program then declares. (`RegExpMatch`'s `groups` makes a
/// `Record`, whose code every program with a regular expression would have.)
fn unnamed_getter(cx: &Ctx, f: &crate::defs::FnInfo<'_>, owner: DefId, m: DefId) -> bool {
    let key = f.name.rsplit('.').next().unwrap_or_default();
    cx.modules[f.module].is_std
        && f.owner == Some(owner)
        && plain_name(key)
        && !any_live(cx)
        && !cx.units_walk.names.1.contains(key)
        && !cx.vtable_of(owner).is_some_and(|v| v.contains(&m))
        && !cx.lazy.live.impl_methods.contains(&m)
}

/// Is `f`, declared by `key`, a setter of std's that takes an `any` (`RegExp`'s `lastIndex`)? In a
/// program without one it is called only where live code writes the property.
fn writes_any(cx: &Ctx, f: &crate::defs::FnInfo<'_>, key: &str) -> bool {
    key.starts_with("set ")
        && cx.modules[f.module].is_std
        && f.params.iter().any(|p| cx.dynamic(p.ty).is_some())
}

/// The `toString()` hook is called by the text glue only (velt_vir `js_string.rs`
/// `push_to_string`), which lowering builds for the operand of a text conversion
/// (`ToString`, `TemplateToString`: `String(x)`, a template, `+` with a string), for a class
/// value in it, an array's element, a union's member; and for an `Error` an `any` holds
/// (`push_dyn_error`). So the `toString` of a class (its own or the one it inherits) is live
/// where live code converts a value whose type holds the class to text, every class's where the
/// operand's type holds a type parameter (its instance may be any class), and `Error`'s and its
/// subclasses' always (with the table's slots, an override's).
pub(super) fn note_texts(cx: &mut Ctx, texts: &[TyId]) {
    let mut found = vec![];
    for &t in texts {
        if !cx.lazy.live.text_types.insert(t) {
            continue;
        }
        let (mut todo, mut seen) = (vec![t], FxHashSet::default());
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            let kind = cx.ty.kind(t).clone();
            match &kind {
                TyKind::Param(_) | TyKind::Op(..) => cx.lazy.live.texts_generic = true,
                TyKind::Adt(d, args) => {
                    found.extend(to_string_of(cx, *d));
                    // A union's members, and an enum's payloads: the text glue writes the
                    // active member (`for_each_variant`), a class through its `toString()`.
                    todo.extend(variant_payloads(cx, *d, args));
                }
                _ => {}
            }
            todo.extend(crate::types::contents(&kind));
        }
    }
    for m in found {
        mark(cx, m);
    }
}

/// The payload types of the variants of enum `d<args>` (a union's members); none for any other
/// definition.
pub(super) fn variant_payloads(cx: &mut Ctx, d: DefId, args: &[TyId]) -> Vec<TyId> {
    let Some(e) = cx.enum_info(d) else {
        return vec![];
    };
    let payloads: Vec<TyId> = (e.variants.iter())
        .flat_map(|v| v.payload.iter().copied())
        .collect();
    payloads.into_iter().map(|p| cx.subst(p, args)).collect()
}

/// The `toString()` method of class `d`: its own, or the nearest base class's.
fn to_string_of(cx: &Ctx, d: DefId) -> Option<DefId> {
    let mut cur = d;
    for _ in 0..64 {
        let a = cx.adt(cur)?;
        if let Some(r) = a.methods.get(hooks::TO_STRING).filter(|r| !r.is_static) {
            return Some(r.def);
        }
        cur = cx.class_of(a.base?)?.0;
    }
    None
}

/// Has class `d` a `[Symbol.dispose]()` method, its own or a base class's?
pub(super) fn disposes(cx: &Ctx, d: DefId) -> bool {
    let mut cur = Some(d);
    for _ in 0..64 {
        let Some(a) = cur.and_then(|d| cx.adt(d)) else {
            return false;
        };
        if a.methods.contains_key(velt_syntax::ast::SYMBOL_DISPOSE) {
            return true;
        }
        cur = a.base.and_then(|b| cx.class_of(b)).map(|c| c.0);
    }
    false
}

/// Is `d` the prelude's `Error` or a class that extends it?
pub(super) fn is_error_class(cx: &Ctx, d: DefId) -> bool {
    let Some(error) = cx.prelude_adt("Error") else {
        return false;
    };
    let mut cur = d;
    for _ in 0..64 {
        if cur == error {
            return true;
        }
        let Some(next) = (cx.adt(cur).and_then(|a| a.base)).and_then(|b| cx.class_of(b)) else {
            return false;
        };
        cur = next.0;
    }
    false
}

/// Is `key` an identifier (`toISOString`), not a symbol, a setter or a name sema made?
fn plain_name(key: &str) -> bool {
    let mut cs = key.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && cs.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}
