//! What a promise's glue calls in a program with no async code: std's hooks, the same on every
//! target, WebAssembly's included (#3905, #2196 J): its peek (`console.log`), its share (a copy)
//! and its identity (`===`, a `Map` key) are std/lang/hooks's `schedPeek`, `schedShare` and
//! `schedFutId`, and no C or runtime function is called.

use super::c_wasi::{check_for, lower_checked_for};
use super::frozen_uncaught::calls;
use crate::vir;

/// Promise-typed members held as `any` in a program with no async code: printed, copied and
/// compared, so their peek, share and identity glue is lowered.
const SRC: &str = include_str!("../../../../tests/golden/lang/any_promise_no_async.velt");

/// The hooks a promise's glue calls.
const HOOKS: [&str; 3] = ["schedPeek", "schedShare", "schedFutId"];

/// What the glue of `Promise<…>` calls on `target`: the hooks of [`HOOKS`] it calls (a symbol
/// ends with the hook's mangled name, `<length><name>`), and its calls of anything but std's
/// functions, other glue, std's allocator (`velt_heap_*`) and thread-local words (`velt_tls_*`).
fn glue_calls(target: &str) -> (Vec<&'static str>, Vec<String>) {
    let (p, sm) = check_for(SRC, target);
    let v: vir::Program = lower_checked_for(&p, &sm, target).unwrap_or_else(|e| panic!("{e}"));
    let called: Vec<String> = (v.funcs.iter())
        .filter(|f| f.symbol.starts_with("_G") && f.symbol.contains("Promise"))
        .flat_map(|f| calls(&v, f))
        .collect();
    let hooks = (HOOKS.into_iter())
        .filter(|h| {
            let tail = format!("{}{h}", h.len());
            called.iter().any(|s| s.ends_with(&tail))
        })
        .collect();
    let other = (called.into_iter())
        .filter(|s| !s.starts_with("_V3std") && !s.starts_with("_G"))
        .filter(|s| !s.starts_with("velt_heap_") && !s.starts_with("velt_tls_"))
        .collect();
    (hooks, other)
}

#[test]
fn a_promises_glue_calls_std_s_hooks_on_every_target() {
    for target in [
        "wasm32-wasip1",
        "wasm32-unknown-unknown",
        "x86_64-unknown-linux-gnu",
    ] {
        let (hooks, other) = glue_calls(target);
        assert_eq!(hooks, HOOKS, "{target}");
        assert!(other.is_empty(), "{target}: {other:?}");
    }
}
