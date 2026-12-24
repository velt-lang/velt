//! The checks after one that ended with errors, which read some expressions otherwise: array
//! literals that keep their literal types (`super`), calls of type guards, defaults that callers
//! leave out (`super::super::asked_defaults`), and `f32`s beside numbers
//! (`body/number_reads.rs`). A program whose first check is clean is not checked again.
//!
//! Nothing that compiled when each `f32` beside a number kept its type may be refused, and what
//! that takes must not reach further than it has to: an `f32` that becomes a number elsewhere
//! prints other digits. So the checks go from the least to the most, each while errors are left:
//! 1. with the literal types the errors ask for, and with the `f32`s read as numbers that they
//!    ask for or come from; then also with a guard that narrows to several members narrowing to the
//!    one it names, where an error that is left asks for that (`Ctx::note_one_member`);
//! 2. with the `f32`s kept in the places whose values reach an error that is left ([`flow`]);
//! 3. the same along the names of members;
//! 4. for a value that reaches an error in a way the walk does not see: with every `f32` of the
//!    program kept, and each one joined with a number read as one; then without the reads, which
//!    is how a program was checked before there were any;
//! 5. with the mixed array literals `as const` as tuples, and what the first asks for;
//! 6. as the first, and with the literal types of the tags that a test could tell a union apart by
//!    (`tag_tests`), then of every tag of those names, then also with the tuples. These come last: a
//!    tag of a literal type may be what another line of the program can't take.

use velt_common::Span;

use super::super::asked_guards;
use super::super::number_reads::{self, keeps_f32s, ALL_KEEP_F32S};
use super::Kept;
use crate::ctx::Ctx;
use flow::{sources, Reach};

#[path = "number_flow.rs"]
mod flow;

/// The step after the last check made (module docs).
#[derive(Clone, Copy, Default)]
enum Step {
    #[default]
    Asked,
    OneMember,
    Flow(Reach),
    All,
    AllAlone,
    Tuples,
    /// With the tags that are tested, then with every one of a name tested (0, 1).
    Tags(usize),
    /// With every one of a name tested, and the tuples.
    TagsAndTuples,
    Done,
}

#[derive(Default)]
pub(crate) struct Retries {
    step: Step,
    /// What the first check's errors ask for.
    asked: Kept,
    /// That and the tags tested; that and every tag of a name tested (`tag_tests`).
    tags: [Kept; 2],
    /// The `f32`s the first check's errors ask to read as numbers, or come from.
    asked_numbers: Vec<Span>,
    numbers: Vec<Span>,
    /// The `f32`s joined with numbers that no error comes from.
    joined: Vec<Span>,
    /// The places that keep their `f32`s.
    places: Vec<Span>,
    /// The program has a mixed array literal `as const`.
    mixed: bool,
    /// A check with tags has been made.
    tagged: bool,
}

/// Did the check that ended in `cx` note anything that a check after it could read otherwise?
pub(crate) fn may_ask(cx: &Ctx) -> bool {
    cx.objects.kept_literals.may_ask() || number_reads::noted(cx)
}

impl Retries {
    /// The check to make after the one that ended in `cx`, with errors: its name, and what it
    /// assumes.
    pub(crate) fn next(&mut self, cx: &mut Ctx) -> Option<(&'static str, Kept)> {
        self.mixed |= cx.objects.kept_literals.mixed;
        loop {
            match self.step {
                Step::Asked => {
                    self.step = Step::OneMember;
                    (self.asked, self.tags) = super::asked(cx);
                    self.numbers = number_reads::found(cx);
                    self.joined = number_reads::joined(cx);
                    let more = sources(cx, &errors(cx), &self.joined, Reach::Members);
                    self.joined.retain(|s| !more.contains(s));
                    self.numbers.extend(more);
                    self.asked_numbers = self.numbers.clone();
                    let asked = !self.asked.literals.is_empty()
                        || !self.asked.guards.is_empty()
                        || !self.asked.left_out.is_empty();
                    if asked || !self.numbers.is_empty() {
                        return Some(("round: kept literals", self.kept(&[])));
                    }
                }
                Step::OneMember => {
                    self.step = Step::Flow(Reach::Variables);
                    if let Some(guards) = asked_guards::one_member(cx, &self.asked.guards) {
                        self.asked.guards = guards;
                        return Some(("round: kept literals", self.kept(&[])));
                    }
                }
                Step::Flow(reach) => {
                    self.step = match reach {
                        Reach::Variables => Step::Flow(Reach::Members),
                        Reach::Members => Step::All,
                    };
                    let more = sources(cx, &errors(cx), &number_reads::places(cx), reach);
                    if !more.is_empty() {
                        self.places.extend(more);
                        let places: Vec<Span> =
                            self.places.iter().map(|&s| keeps_f32s(s)).collect();
                        return Some(("round: kept f32s", self.kept(&places)));
                    }
                }
                Step::All => {
                    self.step = Step::Tuples;
                    let joined = !self.joined.is_empty();
                    self.numbers.append(&mut self.joined);
                    if self.places.is_empty() && number_reads::places(cx).is_empty() {
                        if joined {
                            return Some(("round: kept literals", self.kept(&[])));
                        }
                        continue;
                    }
                    if !self.numbers.is_empty() {
                        self.step = Step::AllAlone;
                    }
                    return Some(("round: every f32 kept", self.kept(&[ALL_KEEP_F32S])));
                }
                Step::AllAlone => {
                    self.step = Step::Tuples;
                    self.numbers.clear();
                    return Some(("round: every f32 kept", self.kept(&[ALL_KEEP_F32S])));
                }
                Step::Tags(i) => {
                    self.step = match i {
                        0 => Step::Tags(1),
                        _ => Step::TagsAndTuples,
                    };
                    let tags = std::mem::take(&mut self.tags[i]);
                    if tags.literals.len() > self.asked.literals.len() {
                        // The guards that the last check read, maybe not the first's (`one_member`).
                        let guards = std::mem::take(&mut self.asked.guards);
                        self.asked = Kept { guards, ..tags };
                        self.numbers = self.asked_numbers.clone();
                        self.tagged = true;
                        return Some(("round: tags", self.kept(&[])));
                    }
                }
                Step::TagsAndTuples => {
                    self.step = Step::Done;
                    if self.mixed && self.tagged {
                        let mut kept = self.kept(&[]);
                        kept.tuples = true;
                        return Some(("round: tags and tuples as const", kept));
                    }
                }
                Step::Tuples => {
                    self.step = Step::Tags(0);
                    if self.mixed {
                        let mut kept = self.kept(&[]);
                        kept.tuples = true;
                        return Some(("round: tuples as const", kept));
                    }
                }
                Step::Done => return None,
            }
        }
    }

    fn kept(&self, places: &[Span]) -> Kept {
        let others = self.numbers.iter().chain(places);
        let mut kept = self.asked.clone();
        for &at in others {
            if !kept.literals.iter().any(|(s, _)| *s == at) {
                kept.literals.push((at, vec![]));
            }
        }
        kept
    }
}

/// Where the errors of the check that ended in `cx` are.
fn errors(cx: &Ctx) -> Vec<Span> {
    let errors = cx.diags.iter().filter(|d| d.is_error());
    errors
        .filter_map(|d| Some(d.labels.first()?.span))
        .collect()
}
