//! [`OWN_TO_JSON`]: may an object of the program have a member `toJSON` of its own that is a
//! function, which `JSON.stringify` calls (std/encoding/json/own_hook.velt, #5873)? Either a type
//! of the program's declares one (`{ toJSON() { … } }`, a class field), or its code writes the text
//! `"toJSON"`, which may be a record's key or that of a write through `any`. Noted for `stdUsed`
//! then, which lowering takes from here ([`program_notes`]), so that other programs carry none of
//! that code. [`FN_METHODS`], which only the program's own code notes too, goes the same way.

use super::std_uses::{THROWN_CALLED, THROWN_MADE};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::TyId;

/// The `stdUsed` name of "an object may have a function `toJSON` of its own" (module docs), and
/// the one `typeOf(v).hasHook` knows a type with such a member by.
pub const OWN_TO_JSON: &str = "ownToJSON";

/// The std module that reads and calls the member, in code only such a program compiles: checking
/// it doesn't add the member slots (`FnCx::note_dyn_members`), noting [`OWN_TO_JSON`] does.
pub(crate) const OWN_JSON_MODULE: &str = "std/encoding/json/own_hook";

/// The `stdUsed` name of "the program's own code calls `bind`, `call` or `apply` through `any`": only
/// then does `Reflect.get` give a method of a `Map` or a `Set` as a function
/// (std/lang/proxy/collection.velt, #6898), code that other programs with a proxy don't carry.
pub const FN_METHODS: &str = "fnMethods";

/// Is `args`, those of a call through `any`, one of `bind`, `call` or `apply` ([`FN_METHODS`])?
pub(super) fn calls_fn_method(args: &[crate::hir::Expr]) -> bool {
    use crate::hir::{ExprKind, Lit};
    let Some(ExprKind::Lit(Lit::Str(name))) = args.get(1).map(|k| &k.kind) else {
        return false;
    };
    velt_common::std_modules::PROXY_FN_KEYS.contains(&name.as_str())
}

/// Notes [`OWN_TO_JSON`] when a type of the program's declares such a member, of the definitions
/// from `from` on.
pub(super) fn own_json_root(cx: &mut Ctx, from: usize) {
    if cx.lazy.live.std_noted.contains(OWN_TO_JSON) {
        return;
    }
    let tys: Vec<TyId> = (cx.info.iter().skip(from))
        .filter_map(|i| match i {
            DefInfo::Adt(a) if !cx.scopes[a.module].is_std => Some(&a.fields),
            _ => None,
        })
        .flatten()
        .filter(|f| f.name == crate::hooks::TO_JSON)
        .map(|f| f.ty)
        .collect();
    let found = (tys.into_iter())
        .any(|t| cx.dynamic(t).is_some() || crate::generated::model::may_be_fn(cx, t));
    if found {
        super::note_std_uses(cx, vec![OWN_TO_JSON.to_string()], vec![]);
    }
}

/// What std notes of a program with a `spawn`: lowering would find it once it has the executor's code for a
/// program without one, and begin again.
const SPAWNS: &str = "spawns";

/// [`OWN_TO_JSON`], [`FN_METHODS`], `STRING_TAG`, `ADDED_KEYS`, `VELT_DEV`, [`SPAWNS`] and that a thrown value may be no `Error` where they were noted, as lowering keeps the `stdUsed` names
/// among those called through `any` (`Program::any_call_names`). By units it is the walk of the
/// program's code that notes them (`units_live_set`), whose state is its own.
pub(crate) fn program_notes(cx: &Ctx) -> Vec<String> {
    let walked = cx.units_walk.state.as_ref().map(|w| &w.lazy.live);
    let lives: Vec<_> = walked.into_iter().chain([&cx.lazy.live]).collect();
    // A check of every body walks none for what is live.
    let every = cx.lazy.modules.is_empty() && !lives.iter().any(|l| l.units);
    let noted = |n: &str| match n {
        THROWN_MADE if every => crate::values_thrown::carries_values(cx),
        THROWN_CALLED => {
            let hook = crate::throws::common::thrown_error(cx);
            every || hook.is_some_and(|h| lives.iter().any(|l| l.live.contains(&h)))
        }
        _ => lives.iter().any(|l| l.std_noted.contains(n)),
    };
    [
        OWN_TO_JSON,
        FN_METHODS,
        THROWN_MADE,
        THROWN_CALLED,
        super::roots::STRING_TAG,
        super::roots::ADDED_KEYS,
        super::roots::VELT_DEV,
        SPAWNS,
    ]
    .into_iter()
    .filter(|n| noted(n))
    .map(|n| format!("\u{1}{n}"))
    .collect()
}

/// The names live code notes (`Program::std_noted`), sorted.
pub(crate) fn all_noted(cx: &Ctx) -> Vec<String> {
    let walked = cx.units_walk.state.as_ref().map(|w| &w.lazy.live);
    let lives = walked.into_iter().chain([&cx.lazy.live]);
    let mut noted: Vec<String> = lives.flat_map(|l| &l.std_noted).cloned().collect();
    noted.sort_unstable();
    noted.dedup();
    noted
}
