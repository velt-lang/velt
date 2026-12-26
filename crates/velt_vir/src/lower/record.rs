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
use velt_sema::hir::{DefId, TyId};

use super::marks::{Mark, Marks};
use super::FuncId;
use crate::vir::AggId;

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
    pub(super) fn each<'a>(&'a self, f: &mut dyn FnMut(&'a Said)) {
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

/// A function with why it is never kept, its questions and its facts, by their numbers in
/// [`Records`].
pub(super) type FunctionRecord<'r> = (FuncId, Option<&'static str>, &'r [u32], &'r [u32]);

impl Records {
    /// Each function's, in the order made.
    pub(super) fn functions(&self) -> Vec<FunctionRecord<'_>> {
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
        all.map(|(f, why, questions, facts)| {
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
                own: (self.functions[&f].own)
                    .or_else(|| Some((why?, std::panic::Location::caller()))),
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
    noted: bool,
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
    /// Whether a function that is never kept has no more noted ([`start`]).
    static STOPS: Cell<bool> = const { Cell::new(false) };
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

/// Note what is asked from now on; `fields` are the places of the counted types' fields. `for_store`:
/// for the store of kept functions, which has no use for the rest of one that is never kept.
pub(super) fn start(fields: impl Iterator<Item = (usize, &'static str)>, for_store: bool) {
    RECORDING.set(true);
    STOPS.set(for_store);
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
pub(super) fn recording() -> bool {
    RECORDS && RECORDING.get()
}

/// A function is built from now on; `noted`: what it asks and tells is noted.
pub(super) fn enter(noted: bool) {
    if recording() {
        // Also in the middle of an answer (`pause`): a poll function is built where its frame
        // is asked for.
        let outer = STATE.replace(State {
            asked: noted,
            told: noted,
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
                noted,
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
            if !open.noted {
                return;
            }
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

/// `f` is lowered again: what it asked and told before isn't its code's (late_answers.rs).
pub(super) fn forget(f: FuncId) {
    if recording() {
        RECORDER.with_borrow_mut(|r| r.done.remove(&f));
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
        // An answer is noted once, and has to be the same all through the pass: who asked for one
        // that isn't is not kept (`Mark::varies`). In a release compiler each function's first
        // time is looked at (`noted`), with debug assertions every time.
        Some((n, false)) => {
            let is = is();
            RECORDER.with_borrow_mut(|r| {
                let known = &mut r.questions.all[n as usize];
                known.varies |= known.is != is;
            });
        }
        None => {}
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
    if STOPS.get() {
        STATE.set(State::default());
    }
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

/// [`asked`] of what the pass may still answer otherwise (keep/again.rs `CHANGING`): whether a
/// closure was made so far, and how.
#[inline(always)]
pub(super) fn asked_now(what: &'static str, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    if on() {
        note_now(what, of(), is());
    }
}

#[inline(never)]
fn note_now(what: &'static str, of: Said, is: Said) {
    RECORDER.with_borrow_mut(|r| {
        let kind = r.questions.kind_at(what.as_ptr() as usize, || what);
        if let Some(serial) = r.open.last().map(|o| o.serial) {
            r.questions.mark_now(serial, kind, of, is);
        }
    });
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
    if !on() {
        return find(Overview(std::marker::PhantomData));
    }
    note_answer(what, of, find, say)
}

/// [`answer_as`] where questions are noted, out of the way of a build that notes none.
#[cold]
#[inline(never)]
fn note_answer<T>(
    what: &'static str,
    of: impl Say,
    find: impl FnOnce(Overview<'_>) -> T,
    say: impl FnOnce(&T) -> Said,
) -> T {
    // What finding it tells is told where it is asked first: whoever asks again tells it too.
    let found = {
        let _apart = apart_answer();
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
