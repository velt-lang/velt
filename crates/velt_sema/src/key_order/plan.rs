//! The plan of a spread literal (`{ ...a, k: v }`): the parts its keys come from, as numbers in the
//! list of the orders a type's literals write (`super`).

use crate::hir::DefId;

/// The first element of a spread's entry in `hir::Program::key_orders` (and, after the result
/// type, in `hir::Program::literal_orders`, where lowering builds a per-object result's word):
/// the keys the spread literal adds, in order, each a field index of the result, or
/// [`PLAN_SOURCE`], a source type, the source's variable (its index in the literal's
/// `hir::spread_lit::SpreadLit::sources`; [`NO_LOCAL`] when it is not one), the
/// number of steps from it to the source and that many pairs, each `(type, field index)` (`h.p`:
/// one) or `(STEP_INDEX, index variable)`, a count and that many `(index in the result, index in the source)` pairs: a source's
/// keys, added in the order its object lists them.
pub const SPREAD_PLAN: u32 = u32::MAX - 2;

/// A source in a [`SPREAD_PLAN`].
pub const PLAN_SOURCE: u32 = u32::MAX - 3;

/// The start of a source that may be a proxy in a [`SPREAD_PLAN`]: the variable that says
/// whether it is one and the variable holding the order its entries come in, a key order word of
/// key numbers (each an index in `SpreadLit::sources`), the number of following parts (the source
/// as it is otherwise), a count and that many indices in the result, one per key number
/// (`u32::MAX`: not in it). One variable twice is a source that says both (`crate::spread_sources`).
pub const PLAN_PROXY: u32 = u32::MAX - 4;

/// The name of the temporary a spread literal is built in when fields are set after it
/// (`{ ...a, ...b }` with an optional field): lowering leaves the key order word of its writes
/// alone, as the word the literal got from its plan already places those keys.
pub const SPREAD_RESULT: &str = "<spread result>";

/// The name of the variable that holds a spread's source for the plan alone, where a later part of
/// the literal may replace it (`body/expr/held_order.rs`).
pub const HELD_SOURCE: &str = "<held source>";

/// As [`HELD_SOURCE`], of a source that stays where it is, but whose type may keep keys it lacks,
/// which a later part of the literal may change (#6319): another name of the source where objects of
/// the type keep none.
pub const KEPT_SOURCE: &str = "<kept source>";

/// As [`HELD_SOURCE`], of a literal with no other spread: nothing asks for the object itself.
pub const ONLY_SOURCE: &str = "<only source>";

/// A step of a [`PLAN_SOURCE`]'s path: an element of an array, at the index in a variable
/// (`(STEP_INDEX, index in SpreadLit::sources)`).
pub const STEP_INDEX: u32 = u32::MAX;

/// A step of a [`PLAN_SOURCE`]'s path: the object an option holds (`(STEP_SOME, 0)`). The source
/// gives its keys only while the option holds one (`{ ...o }` with `o: T | undefined`).
pub const STEP_SOME: u32 = u32::MAX - 1;

/// A [`PLAN_SOURCE`] whose source is not a variable of the literal's function.
pub const NO_LOCAL: u32 = u32::MAX;

/// The parts of a spread plan (after [`SPREAD_PLAN`]): a key, or a source with its pairs.
#[derive(Clone, Copy)]
pub enum PlanPart<'p> {
    Key(u32),
    Source {
        def: DefId,
        /// The variable the source is or is read from, as an index in the literal's
        /// `SpreadLit::sources` ([`NO_LOCAL`] when none).
        local: u32,
        /// The fields read from `local` to the source, each `(type, field index)`.
        path: &'p [[u32; 2]],
        /// `(index in the result, index in the source)`.
        pairs: &'p [[u32; 2]],
    },
    /// A source that may be a proxy ([`PLAN_PROXY`]).
    Proxy {
        proxy: u32,
        word: u32,
        /// How many of the parts after this one are the source's when it is no proxy.
        parts: usize,
        indices: &'p [u32],
    },
}

/// The parts of `plan` (after [`SPREAD_PLAN`]); a malformed rest ends them.
pub fn plan_parts(mut plan: &[u32]) -> impl Iterator<Item = PlanPart<'_>> {
    std::iter::from_fn(move || match plan {
        [] => None,
        [m, source, local, steps, rest @ ..] if *m == PLAN_SOURCE => {
            let s = 2 * *steps as usize;
            let [count, rest @ ..] = rest.get(s..)? else {
                return None;
            };
            let (path, _) = plan[4..4 + s].as_chunks::<2>();
            let n = (*count as usize).min(rest.len() / 2);
            let (pairs, _) = rest[..2 * n].as_chunks::<2>();
            plan = &rest[2 * n..];
            let (def, local) = (DefId(*source), *local);
            Some(PlanPart::Source {
                def,
                local,
                path,
                pairs,
            })
        }
        [m, proxy, word, parts, count, rest @ ..] if *m == PLAN_PROXY => {
            let (indices, rest) = rest.split_at((*count as usize).min(rest.len()));
            plan = rest;
            Some(PlanPart::Proxy {
                proxy: *proxy,
                word: *word,
                parts: *parts as usize,
                indices,
            })
        }
        [m, ..] if *m == PLAN_SOURCE || *m == PLAN_PROXY => None,
        [i, rest @ ..] => {
            plan = rest;
            Some(PlanPart::Key(*i))
        }
    })
}

/// The source types of `plan`.
pub(crate) fn plan_sources(plan: &[u32]) -> impl Iterator<Item = DefId> + '_ {
    plan_parts(plan).filter_map(|p| match p {
        PlanPart::Source { def, .. } => Some(def),
        PlanPart::Key(_) | PlanPart::Proxy { .. } => None,
    })
}

/// Where `plan` (after [`SPREAD_PLAN`]) has types: each source's, and those of the path to it. They are
/// numbers of the program among other numbers, so whoever gives definitions other numbers, or compares
/// two programs, has to go by this.
pub fn plan_types(plan: &[u32]) -> Vec<usize> {
    let mut out = vec![];
    let mut at = 0;
    while let Some(&m) = plan.get(at) {
        at += match m {
            PLAN_SOURCE => {
                let Some(&steps) = plan.get(at + 3) else {
                    break;
                };
                let end = at + 4 + 2 * steps as usize;
                let Some(&count) = plan.get(end) else {
                    break;
                };
                out.push(at + 1);
                let steps = (at + 4..end).step_by(2);
                out.extend(steps.filter(|&i| plan[i] != STEP_INDEX && plan[i] != STEP_SOME));
                end + 1 + 2 * count as usize - at
            }
            PLAN_PROXY => match plan.get(at + 4) {
                Some(&count) => 5 + count as usize,
                None => break,
            },
            _ => 1,
        };
    }
    out
}

/// The types of an order as a type's or a literal's entry has it (`hir::Program::key_orders`,
/// `literal_orders`): those of a spread's plan, or none.
pub fn order_types(order: &[u32]) -> Vec<usize> {
    match order {
        [SPREAD_PLAN, plan @ ..] => plan_types(plan).into_iter().map(|i| i + 1).collect(),
        _ => vec![],
    }
}
