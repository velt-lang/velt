//! The type guards a program needs the narrowing of (#5621). TypeScript gives
//! `entries.filter(isFile)` the type `File[]`; a `File[]` is no `Entry[]` in Velt, and an element
//! that a guard lets through wrongly can't be one. So the call gives an `Entry[]`, as for any
//! callback, until the program needs the other: each call that could narrow is noted
//! ([`Ctx::note_guard_call`]), and when a check ends with errors, the program is checked once
//! more with the calls narrowing that a refused value comes from ([`chosen`], a round of
//! [`super::kept_literals`]). A program without errors is checked as if this were not here.
//!
//! A condition `isFile(e)` of a guard that a constant holds (`guard_consts`) is such a call too:
//! it narrows `e` when an error after it names `e`.

use velt_common::Span;

use crate::ctx::Ctx;

#[path = "asked_guards_flow.rs"]
mod flow;

/// This round's calls (module docs).
#[derive(Clone, Default)]
pub(crate) struct GuardCalls {
    /// Those that narrow.
    pub(super) narrowed: Vec<Span>,
    /// Those that could, by where they are, with the variable a condition narrows.
    candidates: Vec<(Span, Option<String>)>,
    /// A test is looked at for what it would narrow: every guard in it counts.
    trying: bool,
}

crate::units::codec::structs! {
    GuardCalls { narrowed, candidates, trying, }
}

impl GuardCalls {
    /// A round in which the calls `narrowed` narrow.
    pub(super) fn assuming(narrowed: Vec<Span>) -> GuardCalls {
        GuardCalls {
            narrowed,
            ..GuardCalls::default()
        }
    }
}

impl Ctx<'_> {
    /// The call at `span` could narrow what it gives (or `variable`, in a condition). Does it, in
    /// this round?
    pub(crate) fn note_guard_call(&mut self, span: Span, variable: Option<&str>) -> bool {
        let g = &mut self.objects.kept_literals.guards;
        if g.trying || g.narrowed.contains(&span) {
            return true;
        }
        if g.narrowed.is_empty() {
            g.candidates.push((span, variable.map(String::from)));
        }
        false
    }

    /// Runs `f` with every guard counting.
    pub(crate) fn trying_guards(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.objects.kept_literals.guards.trying, on)
    }
}

/// The calls of `guards` that the values of the program's errors come from.
pub(super) fn chosen(cx: &Ctx, guards: &GuardCalls) -> Vec<Span> {
    let mut out: Vec<Span> = vec![];
    if guards.candidates.is_empty() {
        return out;
    }
    let flow = flow::Flow::of(cx);
    for d in cx.diags.iter().filter(|d| d.is_error()) {
        let Some(at) = d.labels.first().map(|l| l.span) else {
            continue;
        };
        // The value itself, else the call it is an argument of (`xs.filter(isFile).map(show)`),
        // and so on outward.
        for part in flow.around(at) {
            let from = flow.sources(part);
            let found = guards.candidates.iter().filter(|(call, variable)| {
                let gives = || from.iter().any(|s| flow::inside(*call, *s));
                match variable {
                    None => gives(),
                    Some(v) => call.file == at.file && call.hi <= at.lo && flow.uses(part, v),
                }
            });
            let before = out.len();
            for (call, _) in found {
                if !out.contains(call) {
                    out.push(*call);
                }
            }
            if out.len() > before {
                break;
            }
        }
    }
    out
}
