//! A string's copy and drop (std/lang/hooks/str_core.velt, #2196 track K S4): lowering calls
//! std's hooks for every copy and drop of a heap string, so they are declared (or their module
//! loaded) once in every program.

use crate::ctx::Ctx;
use crate::hir::DefId;

use super::{demanded, hook_stubs};

/// The hooks of a string's copy, drop, append and concatenation, and of the builder lowering
/// uses for templates and glue (S4 step 3).
const STRING_CORE: [&str; 10] = [
    "str_clone",
    "str_drop",
    "str_append",
    "str_concat",
    "strbuf_new",
    "strbuf_adopt",
    "strbuf_finish",
    "str_push_text",
    "str_push_words",
    "str_push_byte",
];

/// Declares std's copy and drop of a string the first time: lowering calls them for every copy
/// and drop of a heap string. Where the build links their module's object, each is declared and
/// lowering calls the declaration (`hook_stubs::declared_lowered`); otherwise the module is loaded
/// and both are live.
pub(super) fn string_core(cx: &mut Ctx, found: &mut Vec<DefId>) {
    if cx.lazy.string_core || cx.lazy.live.finishing {
        return;
    }
    cx.lazy.string_core = true;
    let hooks = STRING_CORE.map(|name| {
        let h = velt_common::std_hooks::HOOKS
            .iter()
            .find(|h| h.name == name);
        h.expect("ICE: a string core hook missing from the table")
    });
    let mut declared = true;
    for h in hooks {
        declared &= hook_stubs::declared_lowered(cx, h);
    }
    if declared {
        return;
    }
    cx.demand_std(velt_common::std_module!(lang_hooks_str_core));
    for h in hooks {
        found.extend(demanded::hook(cx, &h.qualified()));
    }
}
