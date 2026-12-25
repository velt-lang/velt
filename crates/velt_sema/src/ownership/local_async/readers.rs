//! The library's methods that take their receiver mutably and change nothing a program reads of it
//! ([`super::changes`]).

use crate::ctx::Ctx;
use crate::hir::{Def, DefId};

/// Library methods that take their receiver mutably without changing what a program reads of
/// it: a cache filled while reading (`Headers`, `URLSearchParams`), or a cursor each copy may
/// keep for itself (`RegExp.lastIndex`, a `TextDecoder`'s pending bytes). `(class, methods)`.
const READERS: &[(&str, &[&str])] = &[
    (
        "Headers",
        &[
            "get",
            "has",
            "getSetCookie",
            "forEach",
            "entries",
            "keys",
            "values",
            "toString",
        ],
    ),
    (
        "URLSearchParams",
        &[
            "get", "getAll", "has", "forEach", "entries", "keys", "values", "toString", "size",
        ],
    ),
    ("URL", &["toString", "toJSON"]),
    ("RegExp", &["test", "exec", "toString"]),
    ("TextDecoder", &["decode"]),
    // A lookup makes an object's index.
    (
        "JsonValue",
        &["get", "at", "has", "keys", "len", "stringify", "toJSON"],
    ),
];

/// The words of the compiler's symbols (std/lang/hooks/keys.velt) whose methods change their
/// receiver: `[recordDelete]`, `[recordSetKeyed]`, `[recordExtend]`, `[proxyDefineProperty]`, ….
const SYMBOL_WRITERS: &[&str] = &["Delete", "Set", "Extend", "Define", "Put", "MarkNullProto"];

/// Is function `d` one of the library's [`READERS`], or a step of a loop over a collection?
pub(super) fn reader(cx: &Ctx, d: DefId) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    // A method named by a symbol of the compiler's (`[mapAdvance]`, how a `for…of` loop steps
    // through a collection) only reads it, but for the record's and proxy's writers
    // (`[recordDelete]` of `delete r[k]`, `[recordSet]`, `[proxySet]`, …).
    if let Some((_, symbol)) = f.name.split_once("Symbol(") {
        return !SYMBOL_WRITERS.iter().any(|w| symbol.contains(w));
    }
    if f.name.contains('\u{FFFF}') {
        return true;
    }
    let name = f.name.rsplit("::").next().unwrap_or(&f.name);
    let Some((class, method)) = name.rsplit_once('.') else {
        return false;
    };
    let class = class.split('<').next().unwrap_or(class);
    READERS
        .iter()
        .any(|(c, ms)| *c == class && ms.contains(&method))
}
