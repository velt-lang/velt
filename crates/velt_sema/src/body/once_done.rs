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

/// A check that ended (`notes::Made::once`, in order), and whether it made functions, an arrow above
/// all: nothing else in a default needs the check that made it.
#[derive(Clone, Copy)]
pub(crate) struct OnceDone {
    what: Once,
    pub(in crate::body) made: bool,
}

/// What was checked.
#[derive(Clone, Copy)]
pub(crate) enum Once {
    /// The own field defaults of a class ([`crate::body::field_defaults`]).
    Fields(DefId),
    /// The parameter defaults of a function (`defaults::param_defaults`).
    Params(DefId),
}

/// Checks `what` with `check`; it is marked by the caller.
pub(in crate::body) fn check(cx: &mut Ctx, what: Once, check: impl FnOnce(&mut Ctx)) {
    made_once(cx, |cx| {
        let before = cx.fn_defs.len();
        check(cx);
        // (A std module's functions, loaded meanwhile, stay whatever is undone.)
        let made = cx.fn_defs[before..].iter().any(|d| !cx.collected(*d));
        cx.made.once.push(OnceDone { what, made });
    });
    crate::body::expr::finish_class_objects(cx);
}

/// The checks `list` were undone: they are no longer marked.
pub(in crate::body) fn undone(cx: &mut Ctx, list: Vec<OnceDone>) {
    for OnceDone { what, .. } in list.iter().copied() {
        match what {
            Once::Fields(d) => {
                cx.field_defaults_checked.remove(&d);
                crate::body::redefined_inits::unset(cx, d);
            }
            Once::Params(d) => {
                cx.defaults_checked.remove(&d);
            }
        }
    }
    cx.rec.once_left.extend(list);
}

/// What an undone check made has no body: that live definition `d` names one of them (`refs`)
/// means that something was marked as checked and is not: a debug compiler stops. (A hook's
/// stub has none anyway.) In a reload it is a function that other bodies share, and the edited one
/// was the first to need (`expr/kept_lists.rs`): it is refused.
pub(in crate::body) fn no_orphans(cx: &mut Ctx, d: DefId, refs: &[DefId]) {
    let gone = |r: &&DefId| {
        cx.rec.orphans.contains(r) && crate::body::lazy_std::stub_hook(cx, **r).is_none()
    };
    let reload = cx.for_reload.keeps || cx.asking_again;
    if !(cfg!(debug_assertions) || reload) || cx.rec.orphans.is_empty() {
        return;
    }
    let orphan = refs.iter().find(gone).copied();
    if let Some(r) = orphan.filter(|_| reload) {
        let name = cx.fn_info(r).name.clone();
        let why = format!("the edited function was the first to need `{name}`, which others use");
        cx.rec.again.refuse(why);
        return;
    }
    if let Some(r) = orphan {
        let name = |d: DefId| match (cx.global(d), cx.adt(d)) {
            (Some(g), _) => &g.name,
            (_, Some(a)) => &a.qual_name,
            _ => &cx.fn_info(d).name,
        };
        panic!(
            "ICE: `{}` uses `{}`, which an undone check made",
            name(d),
            name(r)
        );
    }
}

/// Is there nothing for [`check_left`]?
pub(in crate::body) fn none_left(cx: &Ctx) -> bool {
    cx.rec.once_left.is_empty() && cx.literal_hosts.classes.is_empty()
}

/// Checks what was undone and not used since, once no trial is under way: every class and
/// function of the program has its defaults checked. And finishes the objects of classes that wait
/// for it.
pub(in crate::body) fn check_left(cx: &mut Ctx) {
    crate::body::expr::finish_class_objects(cx);
    while let Some(OnceDone { what, .. }) = cx.rec.once_left.pop() {
        match what {
            Once::Fields(d) => crate::body::field_defaults(cx, d),
            Once::Params(d) => crate::body::defaults::param_defaults(cx, d),
        }
    }
}
