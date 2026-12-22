//! The std calls that run a function they are given before they return, and keep none of it (E2,
//! #5224): a collection's method and `new Promise`.

use crate::ctx::Ctx;
use crate::hir::{Callee, Intrinsic};

/// The std collection methods that run a callback they are given before they return, and keep
/// none of it.
const SYNC_METHODS: &[&str] = &[
    "forEach",
    "map",
    "filter",
    "reduce",
    "reduceRight",
    "some",
    "every",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
    "sort",
    "toSorted",
];

/// The std collection methods that keep a function they are given and don't run it.
const STORING_METHODS: &[&str] = &["push", "unshift", "set", "add"];

/// Does a call of `callee` only store the functions it is given in its receiver
/// (`hooks.push((x) => …)`)?
pub(super) fn only_stores(cx: &Ctx, callee: &Callee) -> bool {
    matches!(callee, Callee::Intrinsic(Intrinsic::ArrayPush))
        || std_method(cx, callee).is_some_and(|m| STORING_METHODS.contains(&m.as_str()))
}

/// Is `callee` a std collection's method that runs its callback before it returns
/// (`items.forEach((x) => …)`), or `new Promise`, whose executor it runs at once?
pub(super) fn runs_callbacks_now(cx: &Ctx, callee: &Callee) -> bool {
    let executor = match callee {
        Callee::Def(d, _) => cx.try_fn(*d).is_some_and(|i| {
            let name = i.name.rsplit("::").next().unwrap_or(&i.name);
            cx.modules[i.module].is_std && name.starts_with("promiseNew")
        }),
        _ => false,
    };
    executor || std_method(cx, callee).is_some_and(|m| SYNC_METHODS.contains(&m.as_str()))
}

/// The name of the std collection's method `callee` is, if it is one.
pub(super) fn std_method(cx: &Ctx, callee: &Callee) -> Option<String> {
    let Callee::Def(d, _) = callee else {
        return None;
    };
    let i = cx.try_fn(*d)?;
    if !cx.modules[i.module].is_std {
        return None;
    }
    // `std/prelude/array::T[].forEach`, `…::Map<K, V>.forEach#1` name `T[].forEach`, `Map.forEach`.
    let name = i.name.rsplit("::").next().unwrap_or(&i.name);
    let mut plain = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            '#' if depth == 0 => break,
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let (of, method) = plain.rsplit_once('.')?;
    matches!(of, "T[]" | "Array" | "Map" | "Set" | "ReadonlyArray").then(|| method.to_string())
}
