//! What is checked once per program, at its first use, and marked as checked: the defaults of a
//! class's fields and of a function's parameters. That use may be in a trial that is undone
//! ([`super`]), and what the check made goes with the trial: an arrow in a default is left
//! without a body. So each check is listed here, by which the undoing takes the mark back too
//! ([`undone`]), and the next use, or [`check_left`], checks it again. (Functions and module
//! constants have a `BodyState`, and lists of their own.)
//!
//! ```ts
//! class First { readonly run: (n: number) => number = go; }  // `go`'s body is checked for this
//! function go(n: number) { return box().run(n); }            // `box()` is tried first
//! function box(): Box { new Later(); … }                     // the first use of `Later`
//! class Later { #clock: () => number = () => 1; }
//! ```

use super::made_once;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// Something that was checked, in the order the checks ended (`RecState::once_done`).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OnceDone {
    /// The own field defaults of a class ([`crate::body::field_defaults`]).
    Fields(DefId),
    /// The parameter defaults of a function (`defaults::param_defaults`).
    Params(DefId),
}

/// Checks `what` with `check`; it is marked by the caller.
pub(in crate::body) fn check(cx: &mut Ctx, what: OnceDone, check: impl FnOnce(&mut Ctx)) {
    made_once(cx, |cx| {
        check(cx);
        cx.rec.once_done.push(what);
    });
}

/// The checks `list` were undone: they are no longer marked.
pub(in crate::body) fn undone(cx: &mut Ctx, list: Vec<OnceDone>) {
    for &what in &list {
        match what {
            OnceDone::Fields(d) => {
                cx.field_defaults_checked.remove(&d);
                crate::body::redefined_inits::unset(cx, d);
            }
            OnceDone::Params(d) => {
                cx.defaults_checked.remove(&d);
            }
        }
    }
    cx.rec.once_left.extend(list);
}

/// What an undone check made has no body: that live definition `d` names one of them (`refs`)
/// means that something was marked as checked and is not: a debug compiler stops. (A hook's
/// stub has none anyway.)
pub(in crate::body) fn no_orphans(cx: &Ctx, d: DefId, refs: &[DefId]) {
    let gone = |r: &&DefId| {
        cx.rec.orphans.contains(r) && crate::body::lazy_std::stub_hook(cx, **r).is_none()
    };
    if !cfg!(debug_assertions) || cx.rec.orphans.is_empty() {
        return;
    }
    if let Some(r) = refs.iter().find(gone) {
        let name = |d: DefId| match cx.global(d) {
            Some(g) => &g.name,
            None => &cx.fn_info(d).name,
        };
        panic!(
            "ICE: `{}` uses `{}`, which an undone check made",
            name(d),
            name(*r)
        );
    }
}

/// Is there nothing for [`check_left`]?
pub(in crate::body) fn none_left(cx: &Ctx) -> bool {
    cx.rec.once_left.is_empty()
}

/// Checks what was undone and not used since, once no trial is under way: every class and
/// function of the program has its defaults checked.
pub(in crate::body) fn check_left(cx: &mut Ctx) {
    while let Some(what) = cx.rec.once_left.pop() {
        match what {
            OnceDone::Fields(d) => crate::body::field_defaults(cx, d),
            OnceDone::Params(d) => crate::body::defaults::param_defaults(cx, d),
        }
    }
}
