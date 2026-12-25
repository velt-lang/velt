//! What a function asked while it was lowered (#5249): each question about the whole program with
//! the answer it got. Its code depends on its body and on these alone, so two programs that agree
//! on them lower it to the same code.
//!
//! The questions note themselves: those of ask.rs and whole.rs, and the answers lowering keeps
//! ([`answer`]), each a question of its own. A question whose answer has no spelling here, and `all` there
//! is of something, make the function the program's own ([`Asked::own`]).
//!
//! Only a compiler that has it ([`RECORDS`]) records, and only where it is asked to: nothing in a
//! build reads it, and in a release compiler the questions are gone.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{Def, DefId, TyId};

use super::marks::{Mark, Marks};
use super::FuncId;
use crate::vir::{AggId, Ty};

/// A part of a question or an answer, as ids of this program; `Cx::spelled` gives the text that
/// holds in every program.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Said {
    Num(u64),
    Ty(TyId),
    Def(DefId),
    Text(Rc<str>),
    At(velt_common::Span),
    List(Vec<Said>),
    /// A layout, by its size and fields.
    Agg(AggId),
    /// What sema says of a definition: its digest (`velt_sema::Digests`).
    Content(DefId),
    /// A function, by its symbol.
    Func(FuncId),
    /// An implementation (`Program::impls`).
    Imp(u32),
    /// It has no text that holds in other programs: whoever asks is the program's own.
    Unsaid,
}

impl Said {
    /// Calls `f` with it and with every part of it.
    fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Said)) {
        f(self);
        if let Said::List(l) = self {
            l.iter().for_each(|s| s.each(f));
        }
    }
}

/// What can be said in a question or an answer.
pub(super) trait Say {
    fn say(&self) -> Said;
}

/// Leave to look at more than one answer: at a whole table, at every definition. Nothing makes
/// one but this module, so a read of all there is doesn't compile where nobody took care of what
/// it means for a function that is to be kept:
/// - [`answer`] gives it to work an answer out, which is noted;
/// - [`never_kept`] marks the function being built, which is lowered in every build;
/// - [`between`] is for what no function is built from, as closing the counted types.
#[derive(Clone, Copy)]
pub(super) struct Overview<'a>(std::marker::PhantomData<&'a ()>);

/// What a function asked.
#[derive(Default, Clone, Debug)]
pub(super) struct Asked {
    /// `(what, about what, the answer)`, in the order asked, each once. Working an answer out may
    /// itself tell something (the frame of an `async` function builds it), so another build has to
    /// ask in this order and to stop at the first answer that differs: up to there it asks what
    /// lowering the function would have asked.
    pub questions: Questions,
    /// What it told the counted types (tell.rs): `(which fact, about what)`.
    pub told: Vec<(&'static str, Said)>,
    /// Why the function is the program's own, when it is.
    pub own: Option<(&'static str, &'static std::panic::Location<'static>)>,
}

/// Questions in the order asked, each once.
pub(super) type Questions = Vec<Question>;

pub(super) type Question = (&'static str, Said, Said);

/// What the functions of a pass asked and told: marks (marks.rs), and a list of them per function.
#[derive(Default)]
pub(super) struct Records {
    pub questions: Vec<Mark>,
    pub facts: Vec<Mark>,
    question_lists: Vec<u32>,
    fact_lists: Vec<u32>,
    functions: FxHashMap<FuncId, Record>,
    /// How often a question was asked.
    pub times: u64,
}

/// Where a function's marks are, of [`Records`]' lists.
#[derive(Clone, Copy, Default)]
struct Record {
    questions: (u32, u32),
    facts: (u32, u32),
    own: Option<(&'static str, &'static std::panic::Location<'static>)>,
}

impl Records {
    /// Each function with why it is never kept, its questions and its facts, in the order made.
    pub(super) fn functions(&self) -> Vec<(FuncId, Option<&'static str>, &[u32], &[u32])> {
        let part = |all: &'_ [u32], (a, b): (u32, u32)| a as usize..(b as usize).min(all.len());
        let mut out: Vec<_> = (self.functions.iter())
            .map(|(f, r)| {
                let questions = part(&self.question_lists, r.questions);
                let facts = part(&self.fact_lists, r.facts);
                let own = r.own.map(|(why, _)| why);
                let own = own.or_else(|| {
                    let varies = |q: &u32| self.questions[*q as usize].varies;
                    let varies = self.question_lists[questions.clone()].iter().any(varies);
                    varies.then_some("a question with two answers in a pass")
                });
                (
                    *f,
                    own,
                    &self.question_lists[questions],
                    &self.fact_lists[facts],
                )
            })
            .collect();
        out.sort_unstable_by_key(|r| r.0 .0);
        out
    }

    /// The same as one [`Asked`] per function.
    pub(super) fn by_function(&self) -> FxHashMap<FuncId, Asked> {
        let all = self.functions().into_iter();
        all.map(|(f, _, questions, facts)| {
            let questions = questions.iter().map(|&q| {
                let q = &self.questions[q as usize];
                (q.what, q.of.clone(), q.is.clone())
            });
            let facts = facts.iter().map(|&t| {
                let t = &self.facts[t as usize];
                (t.what, t.of.clone())
            });
            let asked = Asked {
                questions: questions.collect(),
                told: facts.collect(),
                own: self.functions[&f].own,
            };
            (f, asked)
        })
        .collect()
    }

    /// How large it is, for `VELT_LOWER_PROFILE`.
    pub(super) fn sizes(&self) -> String {
        format!(
            "{} functions asked {} times: {} questions in lists, {} different; {} facts, {} different",
            self.functions.len(),
            self.times,
            self.question_lists.len(),
            self.questions.len(),
            self.fact_lists.len(),
            self.facts.len(),
        )
    }
}

/// The digests of the definitions functions asked about.
pub(super) struct DefDigests<'h> {
    known: FxHashMap<DefId, Option<velt_sema::Digest>>,
    of: velt_sema::Digests<'h>,
}

#[derive(Default)]
struct Recorder {
    /// Answers worked out from what the pass was told so far, which its order decides.
    early: FxHashSet<&'static std::panic::Location<'static>>,
    /// The functions being built, innermost last.
    open: Vec<Open>,
    /// How many functions were begun, in all passes: the innermost one's number is its `serial`.
    begun: u32,
    questions: Marks,
    facts: Marks,
    done: FxHashMap<FuncId, Record>,
    /// The names of the counted types' fields, by address (`Boxing::fields`).
    fields: FxHashMap<usize, &'static str>,
}

/// A function being built.
struct Open {
    serial: u32,
    /// Where its marks start in [`Marks::open`].
    questions: usize,
    facts: usize,
    own: Option<(&'static str, &'static std::panic::Location<'static>)>,
    /// What was noted around it.
    outer: State,
}

/// What is noted right now.
#[derive(Clone, Copy, Default)]
struct State {
    asked: bool,
    told: bool,
    /// An answer is being worked out.
    answer: bool,
}

/// Does this compiler record what functions ask: one built with debug assertions, or with the
/// cargo feature `asked` (`cargo build --release -p veltc --features asked`)?
pub const RECORDS: bool = cfg!(any(debug_assertions, feature = "asked"));

thread_local! {
    /// Whether a lowering is recorded, and what is noted right now.
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static STATE: Cell<State> = const {
        Cell::new(State {
            asked: false,
            told: false,
            answer: false,
        })
    };
    /// The innermost function's `Open::serial`.
    static SERIAL: Cell<u32> = const { Cell::new(0) };
    /// Questions the function of a serial noted already: the kind's address, and the serial with
    /// what it is about. Most are asked again and again, so this is looked at first.
    static NOTED: [Cell<(usize, u64)>; NOTED_LEN] =
        const { [const { Cell::new((0, 0)) }; NOTED_LEN] };
    static RECORDER: RefCell<Recorder> = RefCell::default();
}

const NOTED_LEN: usize = 4096;

/// Whether the innermost function has noted the question of `kind` about `of` already, as far as
/// [`NOTED`] knows; it does from now on.
#[inline(always)]
fn noted(kind: usize, of: &Said) -> bool {
    let id = match of {
        Said::Ty(t) => u64::from(t.0),
        Said::Def(d) => 1 << 32 | u64::from(d.0),
        Said::Imp(i) => 2 << 32 | u64::from(*i),
        Said::Func(f) => 3 << 32 | u64::from(f.0),
        Said::List(l) if l.is_empty() => 4 << 32,
        _ => return false,
    };
    let entry = (kind, u64::from(SERIAL.get()) << 35 | id);
    let at = (kind >> 3 ^ kind >> 15 ^ id as usize) % NOTED_LEN;
    NOTED.with(|n| n[at].replace(entry) == entry)
}

/// Note what is asked from now on; `fields` are the places of the counted types' fields.
pub(super) fn start(fields: impl Iterator<Item = (usize, &'static str)>) {
    RECORDING.set(true);
    // Between functions there is nobody to note it for.
    STATE.set(State::default());
    RECORDER.with_borrow_mut(|r| {
        *r = Recorder {
            fields: fields.collect(),
            begun: r.begun,
            ..Recorder::default()
        }
    });
}

/// Notes nothing from now on; what was noted is gone.
pub(super) fn off() -> Records {
    match recording() {
        true => stop(),
        false => Records::default(),
    }
}

/// Stop, with what each function asked.
pub(super) fn stop() -> Records {
    RECORDING.set(false);
    STATE.set(State::default());
    RECORDER.with_borrow_mut(|r| {
        // What `early_answers` tells stays until the next pass.
        let early = std::mem::take(&mut r.early);
        let all = std::mem::take(r);
        (r.early, r.begun) = (early, all.begun);
        Records {
            times: all.questions.asked,
            questions: all.questions.all,
            facts: all.facts.all,
            question_lists: all.questions.done,
            fact_lists: all.facts.done,
            functions: all.done,
        }
    })
}

/// Whether this lowering is recorded.
#[inline(always)]
fn recording() -> bool {
    RECORDS && RECORDING.get()
}

pub(super) fn enter() {
    if recording() {
        // Also in the middle of an answer (`pause`): a poll function is built where its frame
        // is asked for.
        let outer = STATE.replace(State {
            asked: true,
            told: true,
            answer: false,
        });
        RECORDER.with_borrow_mut(|r| {
            r.begun += 1;
            SERIAL.set(r.begun);
            r.open.push(Open {
                serial: r.begun,
                questions: r.questions.open.len(),
                facts: r.facts.open.len(),
                own: None,
                outer,
            });
        });
    }
}

pub(super) fn leave(f: FuncId) {
    if recording() {
        RECORDER.with_borrow_mut(|r| {
            let Some(open) = r.open.pop() else { return };
            STATE.set(open.outer);
            SERIAL.set(r.open.last().map_or(0, |o| o.serial));
            // A function whose view loops are versioned later asks in two goes.
            let before = r.done.get(&f).copied();
            let again = |marks: &mut Marks, start: usize, before: Option<(u32, u32)>| {
                if let Some((a, b)) = before {
                    let mut all = marks.done[a as usize..b as usize].to_vec();
                    let more = marks.open[start..].iter().copied();
                    let more: Vec<u32> = more.filter(|m| !all.contains(m)).collect();
                    all.extend(more);
                    marks.open.truncate(start);
                    marks.open.extend(all);
                }
                marks.close(start)
            };
            let record = Record {
                questions: again(
                    &mut r.questions,
                    open.questions,
                    before.map(|b| b.questions),
                ),
                facts: again(&mut r.facts, open.facts, before.map(|b| b.facts)),
                own: before.and_then(|b| b.own).or(open.own),
            };
            r.done.insert(f, record);
        });
    }
}

/// While it lives, what is asked and told is a table's (or another static's that is one per
/// program), not the function's that first names it: every program builds its own.
pub(super) struct Apart(Option<State>);

pub(super) fn apart() -> Apart {
    Apart(recording().then(|| STATE.replace(State::default())))
}

/// [`apart`] while an answer is worked out.
fn apart_answer() -> Apart {
    let answer = State {
        answer: true,
        ..State::default()
    };
    Apart(recording().then(|| STATE.replace(answer)))
}

impl Drop for Apart {
    fn drop(&mut self) {
        // Where the recording ended meanwhile (`off`), nothing is noted again.
        if let (Some(outer), true) = (self.0, recording()) {
            STATE.set(outer);
        }
    }
}

/// Whether questions are noted now.
#[inline(always)]
pub(super) fn on() -> bool {
    RECORDS && STATE.get().asked
}

/// Whether what is told is noted now.
#[inline(always)]
fn telling() -> bool {
    RECORDS && STATE.get().told
}

/// Mark that the innermost function asked what `kind` finds the kind for, about `of`.
fn note_mark(kind: impl FnOnce(&mut Recorder) -> u32, of: Said, is: impl FnOnce() -> Said) {
    let found = RECORDER.with_borrow_mut(|r| {
        let kind = kind(r);
        let serial = r.open.last()?.serial;
        Some(r.questions.mark(serial, kind, of))
    });
    match found {
        Some((n, true)) => {
            let is = is();
            RECORDER.with_borrow_mut(|r| r.questions.all[n as usize].is = is);
        }
        // An answer is noted once: it has to be the same all through the pass.
        Some((n, false)) if cfg!(debug_assertions) => {
            let is = is();
            RECORDER.with_borrow_mut(|r| {
                let known = &mut r.questions.all[n as usize];
                known.varies |= known.is != is;
            });
        }
        _ => {}
    }
}

/// [`note_mark`] of a fact it told.
fn note_fact(kind: impl FnOnce(&mut Recorder) -> u32, of: Said) {
    RECORDER.with_borrow_mut(|r| {
        let kind = kind(r);
        let Some(serial) = r.open.last().map(|o| o.serial) else {
            return;
        };
        r.facts.mark(serial, kind, of);
    });
}

fn note_own(why: &'static str, at: &'static std::panic::Location<'static>) {
    RECORDER.with_borrow_mut(|r| {
        if let Some(open) = r.open.last_mut() {
            open.own.get_or_insert((why, at));
        }
    });
}

/// `what` was asked about `of`, and `is` is the answer. Here and below the test is inlined where
/// it is asked, and noting is kept out of the way.
#[inline(always)]
pub(super) fn asked(what: &'static str, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    if on() {
        let of = of();
        // With debug assertions each answer is compared with the first (`note_mark`).
        if cfg!(debug_assertions) || !noted(what.as_ptr() as usize, &of) {
            note_asked(what, of, is);
        }
    }
}

#[inline(never)]
fn note_asked(what: &'static str, of: Said, is: impl FnOnce() -> Said) {
    let kind = |r: &mut Recorder| r.questions.kind_at(what.as_ptr() as usize, || what);
    note_mark(kind, of, is);
}

/// [`asked`] of the field of the counted types at `field`.
#[inline(always)]
pub(super) fn asked_field<T>(field: &T, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    if on() {
        let (at, of) = (field as *const T as usize, of());
        if cfg!(debug_assertions) || !noted(at, &of) {
            note_field(at, of, is);
        }
    }
}

#[inline(never)]
fn note_field(at: usize, of: Said, is: impl FnOnce() -> Said) {
    let kind = |r: &mut Recorder| {
        let fields = &r.fields;
        let name = || fields.get(&at).copied().unwrap_or(NO_NAME);
        r.questions.kind_at(at, name)
    };
    note_mark(kind, of, is);
}

/// A field that `Boxing::fields` lacks: no build can ask it again (keep/again.rs).
const NO_NAME: &str = "a field without a name";

/// The function being built told the fact `of` in the field of the pass's facts at `field`: also
/// while an answer is worked out.
#[inline(always)]
pub(super) fn told_field<T>(field: &T, of: impl FnOnce() -> Said) {
    if telling() {
        note_told(field as *const T as usize, of());
    }
}

#[inline(never)]
fn note_told(at: usize, of: Said) {
    let kind = |r: &mut Recorder| {
        let fields = &r.fields;
        let name = || fields.get(&at).copied().unwrap_or("a fact without a name");
        r.facts.kind_at(at, name)
    };
    note_fact(kind, of);
}

/// The function being built names function `f`, which its symbol says: what it does with its
/// answers, not one of them.
#[inline(always)]
pub(super) fn called(f: FuncId) {
    if on() {
        note_named("callee", Said::Func(f));
    }
}

/// The function being built names a static that is one per program: `what` of `of`.
#[inline(always)]
pub(super) fn named(what: &'static str, of: impl FnOnce() -> Said) {
    if telling() {
        note_named(what, of());
    }
}

#[inline(never)]
fn note_named(what: &'static str, of: Said) {
    let kind = |r: &mut Recorder| r.facts.kind_at(what.as_ptr() as usize, || what);
    note_fact(kind, of);
}

/// Works out what the function being built goes by, whose questions it asks itself: none of those
/// on the way is noted.
pub(super) fn aside<T>(find: impl FnOnce() -> T) -> T {
    let _apart = on().then(apart_answer);
    find()
}

/// A table worked out once for the program, whose readers ask it one question at a time. What
/// making it asks and tells is no function's that happens to need it first.
pub(super) fn table<T>(make: impl FnOnce(Overview<'_>) -> T) -> T {
    let _apart = on().then(apart);
    make(Overview(std::marker::PhantomData))
}

/// For a function that reads what no list of questions covers: it is lowered in every build.
#[inline]
#[track_caller]
pub(super) fn never_kept(why: &'static str) -> Overview<'static> {
    own(why);
    Overview(std::marker::PhantomData)
}

/// For what is done while no function is built: closing the counted types, their seed, a splice of
/// `velt dev`, the program's list of work.
#[inline]
#[track_caller]
pub(super) fn between() -> Overview<'static> {
    // Said wrongly, the function being built is not kept: in a build no more than its time is lost.
    own("more than answers, where no function was thought to be built");
    Overview(std::marker::PhantomData)
}

/// [`never_kept`] of the function being built.
#[inline]
#[track_caller]
pub(super) fn own(why: &'static str) {
    if on() {
        let at = std::panic::Location::caller();
        note_own(why, at);
    }
}

/// The function being built reads what the pass was told so far, which depends on the functions
/// built before it: it is never kept. An answer worked out from that is a fault, as whoever asks
/// for it later doesn't show it: [`early_answers`] has the place.
#[inline]
#[track_caller]
pub(super) fn so_far() {
    if recording() {
        let at = std::panic::Location::caller();
        let now = STATE.get();
        if now.asked {
            note_own("what the pass was told so far", at);
        }
        if now.answer {
            RECORDER.with_borrow_mut(|r| r.early.insert(at));
        }
    }
}

/// The places where an answer was worked out from what the pass was told so far.
pub(super) fn early_answers() -> Vec<String> {
    let all = RECORDER.with_borrow(|r| r.early.iter().map(ToString::to_string).collect());
    let mut all: Vec<String> = all;
    all.sort();
    all
}

/// What `find` finds, noted as the answer to `what` about `of`; how it was found isn't: a function
/// depends on the answer alone.
///
/// What finding it tells the pass (the frame of an `async` function builds that function) belongs to
/// the answer, not to the function that asks first: it isn't among what that one told. It is told
/// when the question is first asked in a pass, by whoever asks, and once, as the answer is kept
/// (`Cx`'s memos live for a pass). A kept function's questions are asked with the same code
/// (keep/again.rs), so a build that keeps it is told the same.
#[inline(always)]
pub(super) fn answer<T: Say>(
    what: &'static str,
    of: impl Say,
    find: impl FnOnce(Overview<'_>) -> T,
) -> T {
    answer_as(what, of, find, Say::say)
}

/// [`answer`] whose answer `say` spells.
#[inline(always)]
pub(super) fn answer_as<T>(
    what: &'static str,
    of: impl Say,
    find: impl FnOnce(Overview<'_>) -> T,
    say: impl FnOnce(&T) -> Said,
) -> T {
    // What finding it tells is told where it is asked first: whoever asks again tells it too.
    let found = {
        let _apart = on().then(apart_answer);
        find(Overview(std::marker::PhantomData))
    };
    asked(what, || of.say(), || say(&found));
    found
}

/// Whether global `d` is stored as static data, and then what it is made of.
pub(super) fn stored_def(d: DefId, stored: bool) -> Said {
    Said::List((stored.then_some(Said::Content(d))).into_iter().collect())
}

/// While it lives, nothing is noted: an answer is being worked out that is a question of its own.
pub(super) struct Pause(Option<State>);

pub(super) fn pause() -> Pause {
    Pause(recording().then(|| {
        let now = STATE.get();
        STATE.replace(State {
            asked: false,
            ..now
        })
    }))
}

impl Drop for Pause {
    fn drop(&mut self) {
        // Where the recording ended meanwhile (`off`), nothing is noted again.
        if let (Some(outer), true) = (self.0, recording()) {
            STATE.set(outer);
        }
    }
}

/// [`Asked`] of the function of a symbol, in text that means the same in every program.
#[derive(Clone, Debug)]
pub struct FnAsked {
    pub symbol: String,
    /// Why the function is the program's own, when it is.
    pub own: Option<String>,
    /// `what, about what: the answer`, sorted.
    pub questions: Vec<String>,
    /// What it told the counted types, sorted.
    pub told: Vec<String>,
}

/// [`FnAsked`] of a program.
#[derive(Clone, Debug, Default)]
pub struct AskedProgram {
    pub functions: Vec<FnAsked>,
    /// The functions of the passes before the last, which only find the counted types: what each
    /// asked and told there.
    pub earlier: Vec<Vec<FnAsked>>,
    /// The statics that are one per program and have other contents in another, by index: what
    /// each is, which code that names it means.
    pub statics: Vec<(u32, String)>,
}

impl super::Cx<'_> {
    /// `AskedProgram::statics`.
    fn static_roles(&self) -> Vec<(u32, String)> {
        let mut out = vec![];
        let mut role = |id: crate::vir::StaticId, kind: &str, of: Said| {
            let mut text = format!("{kind} ");
            self.spell_said(&of, &mut text);
            out.push((id.0, text));
        };
        for (key, id) in &self.lay.vtables {
            role(*id, "table", key.say());
        }
        for (t, id) in &self.lay.marks {
            role(*id, "table mark", t.say());
        }
        for ((i, t, slot), id) in &self.lay.slot_tables {
            role(
                *id,
                "slot",
                Said::List(vec![Said::Imp(*i), t.say(), slot.say()]),
            );
        }
        for (key, id) in &self.lay.gen_tables {
            role(*id, "generator", key.say());
        }
        for ((inst, targs), id) in self.all_dicts() {
            role(id, "dictionary", (*inst, targs).say());
        }
        for (d, id) in &self.lay.class_displays {
            role(*id, "display", d.say());
        }
        if let Some(id) = &self.module_desc {
            role(*id, "module", ().say());
        }
        for (t, id) in &self.cycle_descs {
            role(*id, "cycle descriptor", t.say());
        }
        if let Some(id) = &self.cycle_table {
            role(*id, "cycle descriptors", ().say());
        }
        if let Some(id) = &self.symbol_records.table {
            role(*id, "symbols", ().say());
        }
        if let Some(id) = &self.statics_table {
            role(*id, "statics", ().say());
        }
        out
    }

    pub(super) fn said(
        &mut self,
        asked: FxHashMap<FuncId, Asked>,
        earlier: Vec<Vec<FnAsked>>,
    ) -> AskedProgram {
        AskedProgram {
            functions: self.said_by_functions(asked),
            earlier,
            statics: self.static_roles(),
        }
    }

    /// [`FnAsked`] of each function of the pass.
    pub(super) fn said_by_functions(&mut self, asked: FxHashMap<FuncId, Asked>) -> Vec<FnAsked> {
        // For the test of the comparison: a question left out, which must show.
        let dropped = std::env::var("VELT_ASKED_DROP").ok();
        let mut all: Vec<_> = asked.into_iter().collect();
        all.sort_by_key(|(f, _)| f.0);
        let twice = self.spelled_twice(all.iter().map(|(_, a)| a));
        // Of a question by its text, the answers it got: about two types of one spelling it may
        // have two, and which is another build's doesn't show.
        let mut answers: FxHashMap<String, Option<String>> = FxHashMap::default();
        let mut out = vec![];
        for (f, asked) in all {
            let Some(func) = &self.funcs[f.0 as usize] else {
                continue;
            };
            let symbol = func.symbol.clone();
            let mut own = asked
                .own
                .map(|(why, at)| format!("{why} at {}:{}", at.file(), at.line()));
            let mut questions = vec![];
            for (what, of, is) in asked.questions.iter() {
                if Some(*what) == dropped.as_deref() {
                    continue;
                }
                let (mut text, mut answer) = (format!("{what} "), String::new());
                let known = self.spell_said(of, &mut text);
                if !(self.spell_said(is, &mut answer) && known) {
                    own.get_or_insert_with(|| format!("{text}: {answer}"));
                }
                let first = answers
                    .entry(text.clone())
                    .or_insert_with(|| Some(answer.clone()));
                if first.as_ref().is_some_and(|a| *a != answer) {
                    *first = None;
                }
                questions.push((text, answer));
            }
            for of in asked.told.iter().map(|(_, of)| of) {
                of.each(&mut |s| {
                    if let (None, Some(text)) = (&own, twice.get(s)) {
                        own = Some(format!("tells of one of two spelled {text}"));
                    }
                });
            }
            let mut told: Vec<String> = (asked.told.iter())
                .map(|(what, of)| {
                    let mut text = format!("{what} ");
                    if !self.spell_said(of, &mut text) {
                        own.get_or_insert_with(|| text.clone());
                    }
                    text
                })
                .collect();
            told.sort();
            out.push((symbol, own, questions, told));
        }
        let mut out: Vec<FnAsked> = (out.into_iter())
            .map(|(symbol, mut own, questions, told)| {
                let two = |(q, _): &&(String, String)| answers.get(q) == Some(&None);
                if let (None, Some((q, _))) = (&own, questions.iter().find(two)) {
                    own = Some(format!("two answers to {q}"));
                }
                FnAsked {
                    symbol,
                    own,
                    questions: (questions.into_iter())
                        .map(|(q, a)| format!("{q}: {a}"))
                        .collect(),
                    told,
                }
            })
            .collect();
        // Two functions of one symbol are told apart by a number later, in the order they were
        // made.
        let mut seen: FxHashMap<String, usize> = FxHashMap::default();
        for i in 0..out.len() {
            if let Some(first) = seen.insert(out[i].symbol.clone(), i) {
                for i in [first, i] {
                    out[i].own = Some("another function has its symbol".into());
                }
            }
        }
        out
    }

    /// The types and definitions functions said whose spelling another one of them has: told
    /// again by its name, a fact could be about the other.
    fn spelled_twice<'a>(&self, asked: impl Iterator<Item = &'a Asked>) -> FxHashMap<Said, String> {
        let mut seen: FxHashSet<&Said> = FxHashSet::default();
        for a in asked {
            let parts = a.questions.iter().flat_map(|(_, of, is)| [of, is]);
            for p in parts.chain(a.told.iter().map(|(_, of)| of)) {
                p.each(&mut |s| {
                    if matches!(s, Said::Ty(_) | Said::Def(_)) {
                        seen.insert(s);
                    }
                });
            }
        }
        let mut by_text: FxHashMap<String, Vec<&Said>> = FxHashMap::default();
        for s in seen {
            // A type and a definition are told apart by the question.
            let mut text = String::from(if matches!(s, Said::Ty(_)) { "" } else { "def " });
            self.spell_said(s, &mut text);
            by_text.entry(text).or_default().push(s);
        }
        (by_text.into_iter())
            .filter(|(_, all)| all.len() > 1)
            .flat_map(|(text, all)| all.into_iter().map(move |s| (s.clone(), text.clone())))
            .collect()
    }

    /// What sema says of `d`, as another program says it (`velt_sema::Digests`).
    pub(super) fn digest(&self, d: DefId) -> Option<velt_sema::Digest> {
        let mut known = self.digests.borrow_mut();
        let DefDigests { known, of } = known.get_or_insert_with(|| {
            let paths = (self.locs.as_ref()).map_or_else(Vec::new, |m| m.shown_paths());
            let path =
                move |f: velt_common::FileId| paths.get(f.0 as usize).cloned().unwrap_or_default();
            DefDigests {
                known: FxHashMap::default(),
                of: self.hir.digests(path),
            }
        });
        *known.entry(d).or_insert_with(|| of.of(d))
    }

    /// Does the spelling of `t` mean the same type in every program? One of the program's own
    /// doesn't: another program may have another type of that name.
    fn known_everywhere(&self, t: TyId, depth: u32) -> bool {
        use velt_sema::hir::{AdtKind, TyKind};
        // A type that deep is one of the program.
        if depth > 32 {
            return false;
        }
        // A placeholder is its shape, which its name spells.
        if self.is_ph(t) {
            return true;
        }
        let all = |ts: &[TyId]| ts.iter().all(|t| self.known_everywhere(*t, depth + 1));
        match self.raw_kind(t) {
            TyKind::Adt(d, args) => {
                let same = match self.hir.def(*d) {
                    // One with code (a literal with methods or accessors) isn't told by its
                    // fields.
                    Def::Adt(a) if a.name.ends_with(" literal") => self.std_def(*d),
                    Def::Adt(a) if a.kind == AdtKind::Anon => {
                        all(&a.fields.iter().map(|f| f.ty).collect::<Vec<_>>())
                    }
                    _ => self.std_def(*d),
                };
                same && all(args)
            }
            TyKind::Dyn(d, args) => self.std_def(*d) && all(args),
            TyKind::Closure(d) => self.std_def(*d),
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                all(&[*e])
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => all(&[*a, *b]),
            TyKind::Tuple(es) => all(es),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => all(params) && all(&[*ret, *throws]),
            TyKind::Op(_, args) => all(args),
            _ => true,
        }
    }

    /// `d` by name, also what symbols don't name.
    pub(super) fn spelled_def(&self, d: DefId) -> String {
        match self.hir.def(d) {
            Def::Global(g) => g.name.clone(),
            // Several modules may declare one.
            Def::ExternFn(f) => {
                let at = self.locs.as_ref();
                let at = at.and_then(|m| m.loc(f.span).map(|l| m.describe(l)));
                format!("extern {} {}", f.name, at.unwrap_or_default())
            }
            _ => self.def_name(d),
        }
    }

    /// Is `d` std's?
    fn std_def(&self, d: DefId) -> bool {
        let span = match self.hir.def(d) {
            Def::Fn(f) => f.span,
            Def::Adt(a) => a.span,
            Def::Enum(e) => e.span,
            Def::Interface(i) => i.span,
            Def::Global(g) => g.span,
            Def::ExternFn(f) => f.span,
            _ => velt_common::Span::DUMMY,
        };
        self.locs.as_ref().is_some_and(|m| m.is_std(span))
    }

    /// The size and fields of `agg`, those stored inline too: a long one of them by the
    /// fingerprint of its text, as types that hold two of the next one double at each level.
    /// `memo`: the texts so far, for the same reason.
    pub(super) fn agg_text(&self, agg: AggId, memo: &mut FxHashMap<AggId, String>) -> String {
        if let Some(text) = memo.get(&agg) {
            return text.clone();
        }
        let a = &self.aggs[agg.0 as usize];
        let fields = a.fields.iter().map(|(t, at)| match t {
            Ty::Agg(i) => format!("{}@{at}", self.agg_text(*i, memo)),
            t => format!("{t:?}@{at}"),
        });
        let fields = fields.collect::<Vec<_>>().join(" ");
        let mut text = format!("{{{}/{} {fields}}}", a.size, a.align);
        if text.len() > 256 {
            text = format!("#{:x}", crate::fingerprint::fingerprint(&text));
        }
        memo.insert(agg, text.clone());
        text
    }

    /// Append the text of `said`; does it hold in every program?
    pub(super) fn spell_said(&self, said: &Said, out: &mut String) -> bool {
        use std::fmt::Write as _;
        match said {
            Said::Num(n) => _ = write!(out, "{n}"),
            Said::Text(t) => _ = write!(out, "{t:?}"),
            Said::Ty(t) => {
                out.push_str(&self.type_key(*t));
                return self.known_everywhere(*t, 0);
            }
            Said::Agg(a) => out.push_str(&self.agg_text(*a, &mut FxHashMap::default())),
            Said::Content(d) => match self.digest(*d) {
                Some(digest) => _ = write!(out, "{digest:032x}"),
                None => {
                    out.push('?');
                    return false;
                }
            },
            Said::Func(f) => {
                let f = self.funcs.get(f.0 as usize).and_then(Option::as_ref);
                out.push_str(f.map_or("?", |f| &f.symbol));
            }
            Said::Imp(i) => {
                let i = self.hir.imp(*i);
                let of = (i.iface, i.iface_args.as_slice(), i.ty).say();
                return self.spell_said(&of, out);
            }
            Said::Unsaid => {
                out.push('?');
                return false;
            }
            Said::At(s) => {
                let std = self.locs.as_ref().is_some_and(|m| m.is_std(*s));
                let at = self
                    .locs
                    .as_ref()
                    .and_then(|m| m.loc(*s).map(|l| m.describe(l)));
                out.push_str(at.as_deref().unwrap_or("?"));
                return std;
            }
            Said::Def(d) => {
                out.push_str(&self.spelled_def(*d));
                return self.std_def(*d);
            }
            Said::List(l) => {
                out.push('(');
                let mut known = true;
                for (i, s) in l.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    known &= self.spell_said(s, out);
                }
                out.push(')');
                return known;
            }
        }
        true
    }
}
