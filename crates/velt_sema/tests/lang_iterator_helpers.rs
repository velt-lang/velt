//! ES2025's iterator helpers on a `Map`'s or a `Set`'s iterator (`body/iter_helpers.rs`) in a
//! check that cannot load their module (this loader has no load callback, as the check of
//! `velt check --perf` has none): the callbacks are checked with the parameters the helper gives
//! them, so an arrow needs no annotations and an error in its body is reported.

mod common;

use common::programs::{err_src, ok_src};

#[test]
fn a_helper_callback_is_checked_without_the_helpers_module() {
    ok_src(
        "function main() {
           const m = new Map<string, number>([[\"a\", 1], [\"b\", 2]]);
           const h = m.values().map((x, i) => x * 2 + i / 2);
           const k = m.keys().filter((k) => k.length > 0);
           const n = m.values().reduce((acc, x, i) => acc + x * i, 0);
           const t = m.keys().take(1);
           console.log(h, k, n, t);
         }",
    );
}

#[test]
fn an_error_in_a_helper_callback_is_reported_without_the_helpers_module() {
    let r = err_src(
        "function main() {
           const m = new Map<string, number>([[\"a\", 1]]);
           console.log(m.values().map((x) => x.nope));
         }",
    );
    assert!(r.contains("nope"), "{r}");
}
