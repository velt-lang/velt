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
    for &d in &all {
        if cx.global(d).is_some() && !super::lazy_std::deferred(cx, d) {
            super::ensure_global(cx, d);
        }
    }
    let mut fns: Vec<DefId> = cx.fn_defs.iter().copied().filter(|d| d.0 >= from).collect();
    for &d in &fns {
        super::defaults::param_defaults(cx, d);
    }
    super::literal_hosts::ensure_all(cx);
    if crate::throws::thrown_sets::bodies_reversed() {
        fns.reverse();
    }
    for d in fns {
        if !super::lazy_std::deferred(cx, d) {
            super::ensure_body(cx, d);
        }
    }
}

/// Before the bodies of a reload's edited functions are checked: what the check does before it checks any, for
/// the definitions `more` it adds to the program (`crate::collect::collect_more`). The functions' bodies follow the
/// edited ones.
pub(crate) fn before_more(cx: &mut Ctx, more: &[DefId]) {
    let Some(from) = more.iter().map(|d| d.0).min() else {
        return;
    };
    super::literal_hosts::find(cx, from);
    for &d in more {
        super::ensure_global(cx, d);
    }
    for &d in more {
        if cx.try_fn(d).is_some() {
            super::defaults::param_defaults(cx, d);
        }
    }
    super::literal_hosts::ensure_all(cx);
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
