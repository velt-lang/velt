//! [`OWN_TO_JSON`]: may an object of the program have a member `toJSON` of its own that is a
//! function, which `JSON.stringify` calls (std/encoding/json/own_hook.velt, #5873)? Either a type
//! of the program's declares one (`{ toJSON() { … } }`, a class field), or its code writes the text
//! `"toJSON"`, which may be a record's key or that of a write through `any`. Noted for `stdUsed`
//! then, which lowering takes from here ([`own_json_used`]), so that other programs carry none of
//! that code.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::TyId;

/// The `stdUsed` name of "an object may have a function `toJSON` of its own" (module docs), and
/// the one `typeOf(v).hasHook` knows a type with such a member by.
pub const OWN_TO_JSON: &str = "ownToJSON";

/// The std module that reads and calls the member, in code only such a program compiles: checking
/// it doesn't add the member slots (`FnCx::note_dyn_members`), noting [`OWN_TO_JSON`] does.
pub(crate) const OWN_JSON_MODULE: &str = "std/encoding/json/own_hook";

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

/// [`OWN_TO_JSON`] when it was noted, as lowering keeps the `stdUsed` names among those called
/// through `any` (`Program::any_call_names`). By units it is the walk of the program's code that
/// notes it (`units_live_set`), whose state is its own.
pub(crate) fn own_json_used(cx: &Ctx) -> Option<String> {
    let walked = cx.units_walked.as_ref().map(|w| &w.lazy.live);
    let noted =
        (walked.into_iter().chain([&cx.lazy.live])).any(|l| l.std_noted.contains(OWN_TO_JSON));
    noted.then(|| format!("\u{1}{OWN_TO_JSON}"))
}
