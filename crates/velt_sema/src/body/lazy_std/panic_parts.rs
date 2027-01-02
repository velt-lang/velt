//! A panic's message in parts (std/lang/hooks/panic_parts.velt), for WebAssembly.

use super::demanded;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// What [`panic_hooks`] adds: no helpers of a program for another target (`super::is_helper`).
pub(super) const PANIC_HOOKS: &[&str] = &[
    velt_common::std_hook!(panic_starts),
    velt_common::std_hook!(panic_text),
    velt_common::std_hook!(panic_whole),
    velt_common::std_hook!(panic_float),
    velt_common::std_hook!(panic_index),
    velt_common::std_hook!(panic_ends),
    velt_common::std_hook!(panic_exit_at),
];

/// Adds std's panics in parts (panic_parts.velt) to `found` for WebAssembly, where lowering calls them
/// for every check that fails (velt_vir `panic_parts.rs`). Not for one of std's objects that says it
/// whole (`CheckOptions::whole_panics`).
pub(super) fn panic_hooks(cx: &mut Ctx, found: &mut Vec<DefId>) {
    if cx.wasm32 && !cx.whole_panics && !cx.lazy.live.finishing {
        cx.demand_std(velt_common::std_module!(lang_hooks_panic_parts));
        demanded::hooks(cx, PANIC_HOOKS, found);
    }
}
