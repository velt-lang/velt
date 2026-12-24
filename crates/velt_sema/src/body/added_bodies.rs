//! The bodies checked before `lazy_std::reach`, of a whole program, or of std modules added during
//! the check (`crate::std_load`).

use crate::ctx::Ctx;
use crate::hir::DefId;

/// The bodies checked before [`super::lazy_std::reach`], of the definitions from `from` on.
pub(super) fn check_bodies_from(cx: &mut Ctx, from: u32) {
    crate::collect::optional_members::build_method_getters(cx);
    super::literal_hosts::find(cx, from);
    let all: Vec<DefId> = (from..cx.info.len() as u32).map(DefId).collect();
    for &d in &all {
        super::field_defaults(cx, d);
    }
    // Interface methods' defaults before a module constant's initializer may call one
    // (`const P = wrap(() => el.scrollIntoView())`, `arg?` inherited from `Element`).
    super::defaults::iface_defaults(cx, from);
    for &d in &all {
        if cx.global(d).is_some() && !super::lazy_std::deferred(cx, d) {
            super::ensure_global(cx, d);
        }
    }
    let fns: Vec<DefId> = cx.fn_defs.iter().copied().filter(|d| d.0 >= from).collect();
    for &d in &fns {
        super::defaults::param_defaults(cx, d);
    }
    super::literal_hosts::ensure_all(cx);
    for d in fns {
        if !super::lazy_std::deferred(cx, d) {
            super::ensure_body(cx, d);
        }
    }
}

/// The definitions of std modules added during the check (`crate::std_load`): checked as
/// [`check_bodies`] checks the program's, so what stays deferred is the same as if they had been
/// there from the start. What they reach is `reach`'s, which is running.
///
/// A body checked here may demand another std module, which is then added (and its bodies
/// checked) inside this call (#2856). The passes over `from..` here then also see the nested
/// module's definitions, which is fine only because each is memoized (`ensure_body`,
/// `ensure_global`, `param_defaults`): keep them so.
pub(crate) fn check_added(cx: &mut Ctx, from: crate::collect::Added) {
    cx.adding += 1;
    crate::body::expr::virtual_defaults::build_fill_bodies(cx, from.defs);
    check_bodies_from(cx, from.defs);
    cx.adding -= 1;
}
