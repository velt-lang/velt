//! What the units walk ([`super::units_live_set`]) asks of the check beside the definitions it reads:
//! facts of the whole program, some of which a pass finds after a walk
//! (`crate::view_refusal::early::decide` has the program expect views once its bodies are checked).
//! The answer kept is that of the facts it was found with, and a walk goes on when they changed.
//!
//! A question a walk asks of `Ctx` belongs here once a pass after the bodies may change its answer:
//! `VELT_UNITS_WALK_CHECK` stops where an answer kept isn't what a walk finds now
//! ([`super::check::check_kept`]).

use crate::ctx::Ctx;

/// The facts (module docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Yes or no each.
    flags: [bool; 11],
    /// How many types the program spreads a value of (`Views::spreads`), and how many hooks its
    /// bodies asked for (`Lazy::asked_hooks`).
    counts: [usize; 2],
}

/// The facts as they are now.
pub(super) fn now(cx: &Ctx) -> Facts {
    let views = &cx.object_impls.views;
    Facts {
        flags: [
            views.expected,
            views.extends,
            views.literals_taken,
            !views.tests.is_empty(),
            cx.nothing_slots,
            cx.objects.record_fills,
            cx.added_props,
            cx.write_refusals,
            cx.any.is_some_and(|a| a.members),
            crate::error_message::on(cx),
            crate::extra_keys::named::any(cx),
        ],
        counts: [views.spreads.len(), cx.lazy.asked_hooks.len()],
    }
}
