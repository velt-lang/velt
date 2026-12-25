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
    pub told: InOrder<(&'static str, Said)>,
    /// Why the function is the program's own, when it is.
    pub own: Option<(&'static str, &'static std::panic::Location<'static>)>,
}

/// Questions in the order asked, each once.
pub(super) type Questions = InOrder<Question>;

pub(super) type Question = (&'static str, Said, Said);

/// What was noted, in the order it was, each once.
#[derive(Clone, Debug)]
pub(super) struct InOrder<T> {
    list: Vec<T>,
    seen: FxHashSet<T>,
}

impl<T> Default for InOrder<T> {
    fn default() -> Self {
        InOrder {
            list: vec![],
            seen: FxHashSet::default(),
        }
    }
}

impl<T: Clone + Eq + std::hash::Hash> InOrder<T> {
    fn insert(&mut self, x: T) {
        if self.seen.insert(x.clone()) {
            self.list.push(x);
        }
    }

    pub(super) fn len(&self) -> usize {
        self.list.len()
    }

    pub(super) fn iter(&self) -> std::slice::Iter<'_, T> {
        self.list.iter()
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
    /// The functions being built, innermost last, and between them the answers being worked out:
    /// what each asked, whether questions were noted before, whether it is an answer.
    open: Vec<(Asked, bool, bool)>,
    done: FxHashMap<FuncId, Asked>,
    /// The names of the counted types' fields, by address (`Boxing::fields`).
    fields: FxHashMap<usize, &'static str>,
}

/// Does this compiler record what functions ask: one built with debug assertions, or with the
/// cargo feature `asked` (`cargo build --release -p veltc --features asked`)?
pub const RECORDS: bool = cfg!(any(debug_assertions, feature = "asked"));

thread_local! {
    /// Whether a lowering is recorded, and whether questions are noted right now.
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static ON: Cell<bool> = const { Cell::new(false) };
    static RECORDER: RefCell<Recorder> = RefCell::default();
}

/// Note what is asked from now on; `fields` are the places of the counted types' fields.
pub(super) fn start(fields: impl Iterator<Item = (usize, &'static str)>) {
    RECORDING.set(true);
    ON.set(true);
    RECORDER.with_borrow_mut(|r| {
        *r = Recorder {
            fields: fields.collect(),
            ..Recorder::default()
        }
    });
}

/// Notes nothing from now on.
pub(super) fn off() {
    if recording() {
        stop();
    }
}

/// Stop, with what each function asked.
pub(super) fn stop() -> FxHashMap<FuncId, Asked> {
    RECORDING.set(false);
    ON.set(false);
    RECORDER.with_borrow_mut(|r| {
        // What `early_answers` tells stays until the next pass.
        r.open.clear();
        std::mem::take(&mut r.done)
    })
}

/// Whether this lowering is recorded.
#[inline(always)]
fn recording() -> bool {
    RECORDS && RECORDING.get()
}

/// Is no function being built, nor an answer worked out, as far as this records it?
pub(super) fn between_functions() -> bool {
    !recording() || RECORDER.with_borrow(|r| r.open.is_empty())
}

pub(super) fn enter() {
    if recording() {
        // Also in the middle of an answer (`pause`): a poll function is built where its frame
        // is asked for.
        let outer = ON.replace(true);
        RECORDER.with_borrow_mut(|r| r.open.push((Asked::default(), outer, false)));
    }
}

pub(super) fn leave(f: FuncId) {
    if recording() {
        RECORDER.with_borrow_mut(|r| {
            let (asked, outer, _) = r.open.pop().unwrap_or_default();
            ON.set(outer);
            // A function whose view loops are versioned later asks in two goes.
            let all = r.done.entry(f).or_default();
            asked
                .questions
                .list
                .into_iter()
                .for_each(|q| all.questions.insert(q));
            asked.told.list.into_iter().for_each(|t| all.told.insert(t));
            all.own = all.own.or(asked.own);
        });
    }
}

/// While it lives, what is asked and told is a table's (or another static's that is one per
/// program), not the function's that first names it: every program builds its own.
pub(super) struct Apart(bool);

pub(super) fn apart() -> Apart {
    enter();
    Apart(recording())
}

/// [`apart`] while an answer is worked out.
fn apart_answer() -> Apart {
    let a = apart();
    RECORDER.with_borrow_mut(|r| r.open.last_mut().map(|f| f.2 = true));
    a
}

impl Drop for Apart {
    fn drop(&mut self) {
        if self.0 {
            RECORDER.with_borrow_mut(|r| {
                let (_, outer, _) = r.open.pop().unwrap_or_default();
                ON.set(outer);
            });
        }
    }
}

/// Whether questions are noted now.
#[inline(always)]
pub(super) fn on() -> bool {
    RECORDS && ON.get()
}

fn note(f: impl FnOnce(&mut Asked)) {
    RECORDER.with_borrow_mut(|r| r.open.last_mut().map(|(a, ..)| f(a)));
}

/// `what` was asked about `of`, and `is` is the answer. Here and below the test is inlined where
/// it is asked, and noting is kept out of the way.
#[inline(always)]
pub(super) fn asked(what: &'static str, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    if on() {
        note_asked(what, of, is);
    }
}

#[cold]
#[inline(never)]
fn note_asked(what: &'static str, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    let q = (what, of(), is());
    note(|a| a.questions.insert(q));
}

/// [`asked`] of the field of the counted types at `field`.
#[inline(always)]
pub(super) fn asked_field<T>(field: &T, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    if on() {
        note_field(field as *const T as usize, of, is);
    }
}

#[cold]
#[inline(never)]
fn note_field(at: usize, of: impl FnOnce() -> Said, is: impl FnOnce() -> Said) {
    match RECORDER.with_borrow(|r| r.fields.get(&at).copied()) {
        Some(what) => note_asked(what, of, is),
        None => own("a field without a name"),
    }
}

/// The function being built told the fact `of` in the field of the pass's facts at `field`: also
/// while an answer is worked out.
#[inline(always)]
pub(super) fn told_field<T>(field: &T, of: impl FnOnce() -> Said) {
    if recording() {
        note_told(field as *const T as usize, of());
    }
}

#[cold]
#[inline(never)]
fn note_told(at: usize, of: Said) {
    RECORDER.with_borrow_mut(|r| {
        let what = r
            .fields
            .get(&at)
            .copied()
            .unwrap_or("a fact without a name");
        r.open.last_mut().map(|(a, ..)| a.told.insert((what, of)));
    });
}

/// The function being built names function `f`, which its symbol says: what it does with its
/// answers, not one of them.
#[inline(always)]
pub(super) fn called(f: FuncId) {
    if on() {
        note(|a| a.told.insert(("callee", Said::Func(f))));
    }
}

/// The function being built names a static that is one per program: `what` of `of`.
#[inline(always)]
pub(super) fn named(what: &'static str, of: impl FnOnce() -> Said) {
    if recording() {
        note_named(what, of());
    }
}

#[cold]
#[inline(never)]
fn note_named(what: &'static str, of: Said) {
    note(|a| a.told.insert((what, of)));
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
        note(|a| _ = a.own.get_or_insert((why, at)));
    }
}

/// The function being built reads what the pass was told so far, which depends on the functions
/// built before it: it is never kept. An answer worked out from that is a fault, as whoever asks
/// for it later doesn't show it: [`early_answers`] has the place.
#[inline]
#[track_caller]
pub(super) fn so_far() {
    if on() {
        let at = std::panic::Location::caller();
        RECORDER.with_borrow_mut(|r| {
            if let Some((a, _, answer)) = r.open.last_mut() {
                a.own.get_or_insert(("what the pass was told so far", at));
                if *answer {
                    r.early.insert(at);
                }
            }
        });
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
pub(super) struct Pause(bool);

pub(super) fn pause() -> Pause {
    Pause(RECORDS && ON.replace(false))
}

impl Drop for Pause {
    fn drop(&mut self) {
        if RECORDS {
            ON.set(self.0);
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
