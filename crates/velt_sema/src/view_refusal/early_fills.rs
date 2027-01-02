//! Conversions that stop, known before a round goes on from the program's own bodies.
//!
//! An `any` given to an object type with fewer fields is built from the object's member slots
//! (`Views::fills`), or stops where the program would lose a write to the copy. It stops for lack of
//! the slots, so where nothing else gives the program any (`Ctx::fills_stopped`), the program was
//! checked once more without them. No body is checked otherwise for that: the slots are one flag,
//! which the walk of std (`body::lazy_std::reach`) and lowering read. So [`decide`] asks before the
//! walk and takes the flag back, and the round goes on as the next one would.
//!
//! What the walk brings is not known yet: std's code is not asked for its writes, and what its bodies
//! convert to `any` is missing. The end of the round asks again. Where it finds that the conversions
//! needn't stop, the program is checked once more, and that round asks at its end alone
//! (`Assumed::fills_late`).
//!
//! Where something else has given the slots by then, also a body of std that the program's bodies
//! had checked, the next round would have them too, and none is made.
//!
//! **Sized numbers.** A type with an `f32`, or an array of them, is built from a literal's `number`s,
//! but an object made as that type has the fields themselves and needs no slots. Where no other type is
//! asked for and the program makes no `any` of an object that would be converted ([`Ctx::fills_made`]),
//! they are taken back too: with them each array of the type's may be a view, which every read pays for.
//! The end of the round asks again.
//!
//! `VELT_FILLS_ROUND=1` turns this off (for the tests, which compare the two).

use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::units::Stage;

/// What this round decided about its conversions that may stop.
#[derive(Clone, Default)]
pub(crate) struct EarlyFills {
    /// Something other than a conversion that may stop gives this round's program the member slots
    /// (`AnyDefs::members`): code of its own, or the views it expects (`Ctx::fills_stopped`).
    pub(crate) members_asked: bool,
    /// Anything other than such a conversion gave them, std's code included.
    pub(crate) members_noted: bool,
    /// Asked, or not to be asked, before the end.
    asked: bool,
    /// They stop: the program has no member slots of theirs.
    taken: bool,
    /// Taken back as no object would be converted.
    unmade: bool,
}

impl EarlyFills {
    /// At the start of a round; `late`: `Assumed::fills_late`.
    pub(crate) fn start(&mut self, late: bool) {
        self.asked = late;
        self.taken = false;
        self.unmade = false;
    }

    pub(super) fn taken(&self) -> bool {
        self.taken
    }
}

impl Ctx<'_> {
    /// At the end of a round that took the slots back as no object would be converted: does one turn up
    /// after all? `None` in any other round.
    pub(super) fn fills_made_late(&mut self, assumed: &mut Assumed) -> Option<bool> {
        if !self.fills_early.unmade {
            return None;
        }
        let made = self.object_impls.views.fills_wider || self.fills_made();
        assumed.fills_late |= made;
        Some(made)
    }

    /// Does the program make an `any` of an object that a type of [`Views::fills`] would be built from:
    /// one of another type with one of its fields, or whose fields are not known from its type?
    ///
    /// [`Views::fills`]: crate::object_view_demand::Views::fills
    pub(super) fn fills_made(&mut self) -> bool {
        let mut fills = self.object_impls.views.fills.clone();
        fills.sort_unstable();
        fills.dedup();
        self.view_sources().into_iter().any(|s| {
            let open = self.view_record(s).is_some();
            let hidden = open || self.view_class(s) || self.literal_struct(s);
            (open || !self.declared_by_std(s))
                && fills
                    .iter()
                    .any(|&t| !self.one_type(s, t) && (hidden || self.shares_field(s, t)))
        })
    }
}

/// Once the program's own bodies are checked, before std is walked (module docs).
pub(crate) fn decide(cx: &mut Ctx) {
    let views = &cx.object_impls.views;
    let std = cx.makes_unit() || cx.units && cx.units_stage == Stage::Both && cx.both_std_end == 0;
    let none = views.fills.is_empty() || views.no_fills || views.refused || views.expected;
    if std || none || cx.fills_early.asked || cx.fills_early.members_asked || off() {
        return;
    }
    cx.fills_early.asked = true;
    // A walk that saw the slots has made more of std live than the next round has.
    if cx.lazy.every_method_live() {
        return crate::timings::mark("mark: stopped fills asked at the end (std was walked)");
    }
    if cx.fills_early.members_noted {
        cx.fills_early.members_asked = true;
        return;
    }
    if !cx.object_impls.views.fills_wider && !cx.fills_made() {
        crate::timings::mark("mark: no object to fill a type with sized numbers from");
        cx.fills_early.unmade = true;
        cx.object_impls.views.no_fills = true;
        return set_members(cx, false);
    }
    // Taken back before the question, which may walk std (in a check by units, for what the program
    // reaches): one that saw the slots would keep more of it live, code that asks for them among it.
    set_members(cx, false);
    let stops = crate::timings::pass("stopped fills: early", || {
        crate::object_copies::note_own_view_uses(cx);
        cx.views_early.ask_now(true);
        let (accepted, all, _) = cx.accepted_views();
        cx.views_early.ask_now(false);
        // With views the program is checked again, and has the slots.
        (accepted.is_empty() || !all) && cx.object_impls.views.stopped
    });
    if !stops {
        return set_members(cx, true);
    }
    crate::timings::mark("mark: stopped fills without a round");
    cx.fills_early.taken = true;
    cx.object_impls.views.no_fills = true;
}

fn set_members(cx: &mut Ctx, on: bool) {
    if let Some(a) = &mut cx.any {
        a.members = on;
    }
}

fn off() -> bool {
    std::env::var_os("VELT_FILLS_ROUND").is_some_and(|v| v == "1")
}
