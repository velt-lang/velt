//! Under `velt dev` a class of std's has the same slots whatever else of std is loaded. A method gets a slot where
//! a loaded class overrides it (`classes`), so `new TextEncoder()` put into a running program would give
//! `ViewBytes` another table than the one its objects have, and taking it out again another than a build of the
//! sources gives. A built program has no version before it, and gets the slots it needs alone.

use std::collections::BTreeSet;

use crate::ctx::Ctx;
use crate::hir::DefId;

/// The methods of std's classes that a class of another std module overrides, by their keys, in the class that
/// introduces them. `a_class_of_std_s_has_the_same_table_whatever_is_loaded` (tests/std_slots.rs) compares it with
/// std.
///
/// Not `Error`'s `cause`, which one class of tasks overrides: what a slot holds is compiled, and that of `cause`
/// brings the class of an error's rarer values into a program that has no such error. The first save with one,
/// which counts them, would restart it.
pub const OVERRIDDEN_ACROSS_STD: &[(&str, &[&str])] = &[
    (
        "std/compress/brotli/position_table::PositionTable",
        &["shift"],
    ),
    (
        "std/io/streams/byte_source::ByteSource",
        &[
            "\u{FFFF}Symbol(bodyType)",
            "\u{FFFF}Symbol(byteChunks)",
            "\u{FFFF}Symbol(wholeBody)",
        ],
    ),
    (
        "std/lang/bytes/view_bytes::ViewBytes",
        &[
            "\u{FFFF}Symbol(viewBytes)",
            "\u{FFFF}Symbol(viewRange)",
            "\u{FFFF}Symbol(viewUint8)",
        ],
    ),
    ("std/lang/performance/entry::PerformanceEntry", &["toJSON"]),
    (
        "std/lang/typed_array/base::TypedArray",
        &[
            "\u{FFFF}Symbol(typedArrayGet)",
            "\u{FFFF}Symbol(typedArrayPut)",
            "\u{FFFF}Symbol(velt.typedArray.kind)",
        ],
    ),
    (
        "std/lang/typed_array/buffer_view::BufferView",
        &[
            "buffer",
            "byteLength",
            "byteOffset",
            "toString",
            "\u{FFFF}Symbol(viewEmptyText)",
            "\u{FFFF}Symbol(viewSize)",
        ],
    ),
    (
        "std/net/http/fetch/blob::Blob",
        &["\u{FFFF}Symbol(nodejs.util.inspect.custom)"],
    ),
    (
        "std/prelude/errors::Error",
        &["name", "set name", "toString"],
    ),
];

/// Adds those of the classes `adts` to the `overridden` ones, by the class that introduces the method.
pub(super) fn add(cx: &Ctx, adts: &[DefId], overridden: &mut BTreeSet<(DefId, String)>) {
    if !cx.lazy.jit {
        return;
    }
    for &d in adts.iter().filter(|d| cx.declared_in_std(**d)) {
        let Some(a) = cx.adt(d) else {
            continue;
        };
        let module = &cx.modules[a.module].path;
        let is_it = |class: &str| class.split_once("::") == Some((module, &a.name));
        let listed = (OVERRIDDEN_ACROSS_STD.iter()).find(|(class, _)| is_it(class));
        let keys = listed.map_or(&[][..], |(_, keys)| keys);
        overridden.extend(keys.iter().map(|key| (d, key.to_string())));
    }
}
