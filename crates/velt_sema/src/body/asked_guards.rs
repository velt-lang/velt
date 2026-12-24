//! The type guards a program needs the narrowing of (#5621). TypeScript gives
//! `entries.filter(isFile)` the type `File[]`; a `File[]` is no `Entry[]` in Velt, and an element
//! that a guard lets through wrongly can't be one. So the call gives an `Entry[]`, as for any
//! callback, until the program needs the other: each call that could narrow is noted
//! ([`Ctx::note_guard_call`]), and when a check ends with errors, the program is checked once
//! more with the calls narrowing that a refused value comes from ([`chosen`], a round of
//! [`super::kept_literals`]). A program without errors is checked as if this were not here.
//!
//! A condition `isFile(e)` of a guard that a constant holds (`guard_consts`) is such a call too:
//! it narrows `e` when an error after it names `e`. So is one that several members of a union
//! satisfy (`predicates`), the other way around: it narrows to them all, and to the one it names
//! where the program needs that.

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::ctx::Ctx;

#[path = "asked_guards_flow.rs"]
mod flow;

/// This round's calls (module docs).
#[derive(Clone, Default)]
pub(crate) struct GuardCalls {
    /// Those that narrow, sorted.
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
    /// The call at `span` could narrow what it gives (or `variable`, in a condition; `.f` for a
    /// field path of `this` that ends in `f`). Does it, in this round?
    pub(crate) fn note_guard_call(&mut self, span: Span, variable: Option<&str>) -> bool {
        let g = &mut self.objects.kept_literals.guards;
        if g.trying
            || g.narrowed
                .binary_search_by_key(&order(&span), order)
                .is_ok()
        {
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

/// The calls of `guards` that the values of the program's errors come from, sorted.
pub(super) fn chosen(cx: &Ctx, guards: &GuardCalls) -> Vec<Span> {
    if guards.candidates.is_empty() {
        return vec![];
    }
    let flow = flow::Flow::of(cx);
    let (mut calls, mut tests): (Vec<Span>, FxHashMap<usize, Vec<Span>>) = Default::default();
    for (call, variable) in &guards.candidates {
        match variable {
            None => calls.push(*call),
            Some(v) => {
                let id = match v.strip_prefix('.') {
                    Some(member) => flow.member(member),
                    None => flow.variable(v, *call),
                };
                if let Some(v) = id {
                    tests.entry(v).or_default().push(*call);
                }
            }
        }
    }
    calls.sort_by_key(order);
    let mut finder = flow.finder(&calls);
    let tested = flow.uses_of(|id| tests.contains_key(&id));
    let mut out: Vec<Span> = vec![];
    for d in cx.diags.iter().filter(|d| d.is_error()) {
        let Some(at) = d.labels.first().map(|l| l.span) else {
            continue;
        };
        // The variables a condition before it narrows, in the value or the nearest expression
        // around it, in its function, that uses one (`a + 1`, refused at the `1`).
        let before_it = out.len();
        for part in flow.around_in_function(at) {
            let known = out.len();
            for v in tested.used_in(part) {
                if let Some(calls) = tests.get_mut(&v) {
                    let before = calls.extract_if(.., |c| c.file == at.file && c.hi <= at.lo);
                    out.extend(before);
                }
            }
            if out.len() > known {
                break;
            }
        }
        // The value itself, else the call it is an argument of (`xs.filter(isFile).map(show)`),
        // and so on outward.
        if let Some(part) = flow.around(at).find(|part| finder.finds(*part)) {
            out.extend(finder.take(part).into_iter().map(|i| calls[i]));
        }
        // None of them: the value may come from a tested variable by way of others
        // (`[x].map((y) => y.size)`), so every test before it in its function counts.
        if out.len() == before_it && !tests.is_empty() {
            let function = flow.declared_around(at);
            for calls in tests.values_mut() {
                let near = |c: &Span| flow.declared_around(*c) == function;
                out.extend(calls.extract_if(.., |c| c.file == at.file && c.hi <= at.lo && near(c)));
            }
        }
    }
    out.sort_by_key(order);
    out.dedup();
    out
}

fn order(s: &Span) -> (u32, u32, u32) {
    (s.file.0, s.lo, s.hi)
}
