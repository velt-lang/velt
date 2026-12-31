//! The rest entries of dynamic values converted to a function type in a body (`o.f as () => void`,
//! `body/expr/hidden_entry.rs` `dynamic_entry`). A closure with one passes on what a later widening
//! adds (module docs of `super`), but a program that has any pays for it wherever a function is
//! called through `any`. Which values are widened is known when every body is checked: so the
//! entry is made with the closure, and given to it here.

use super::{Event, Unwrap};
use crate::ctx::Ctx;
use crate::hir::{DefId, FnWrapped, TyId};

/// Give each closure whose entry waits its entry, if the program widens a value of its type.
pub(crate) fn settle_entries(cx: &mut Ctx) {
    let waiting: Vec<(TyId, DefId)> = (cx.fn_hiding.iter())
        .filter_map(|e| match e {
            Event::Hide {
                ty,
                unwrap: Unwrap::Waiting(entry),
                ..
            } => Some((*ty, *entry)),
            _ => None,
        })
        .collect();
    if waiting.is_empty() {
        return;
    }
    let widened = cx.widened_fns();
    let mut given = false;
    for (ty, entry) in waiting {
        let widens = cx.widens_fn(&widened, ty);
        let Some(&FnWrapped::Entry(closure)) = cx.generic_fns.wrappers.get(&entry) else {
            continue;
        };
        let Some(wrapped) = cx.generic_fns.wrappers.get_mut(&closure) else {
            continue;
        };
        // (A check of what an edit changed finds what the one before gave it.)
        let (FnWrapped::Local(l) | FnWrapped::HiddenLocal(l, _)) = *wrapped else {
            continue;
        };
        *wrapped = match widens {
            true => FnWrapped::HiddenLocal(l, entry),
            false => FnWrapped::Local(l),
        };
        if widens && crate::body::lazy_std::is_live(cx, closure) {
            crate::body::lazy_std::mark_live(cx, entry);
            given = true;
        }
    }
    if given {
        crate::body::lazy_std::reach(cx);
    }
}

/// What a hide is once [`settle_entries`] ran.
pub(super) fn settled(cx: &Ctx, unwrap: Unwrap) -> Unwrap {
    let Unwrap::Waiting(entry) = unwrap else {
        return unwrap;
    };
    let wrappers = &cx.generic_fns.wrappers;
    let has = match wrappers.get(&entry) {
        Some(FnWrapped::Entry(closure)) => {
            matches!(wrappers.get(closure), Some(FnWrapped::HiddenLocal(_, e)) if *e == entry)
        }
        _ => false,
    };
    match has {
        true => Unwrap::Cast,
        false => Unwrap::No,
    }
}
