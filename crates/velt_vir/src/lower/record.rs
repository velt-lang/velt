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
    /// What sema says of a definition, with a function's body or without.
    Content(DefId, bool),
    /// A function, by its symbol.
    Func(FuncId),
    /// An implementation (`Program::impls`).
    Imp(u32),
    /// It has no text that holds in other programs: whoever asks is the program's own.
    Unsaid,
}

/// What can be said in a question or an answer.
pub(super) trait Say {
    fn say(&self) -> Said;
}

/// What a function asked.
#[derive(Default, Clone, Debug)]
pub(super) struct Asked {
    /// `(what, about what, the answer)`.
    pub questions: FxHashSet<(&'static str, Said, Said)>,
    /// What it told the counted types (tell.rs): `(which fact, about what)`.
    pub told: FxHashSet<(&'static str, Said)>,
    /// Why the function is the program's own, when it is.
    pub own: Option<(&'static str, &'static std::panic::Location<'static>)>,
}

#[derive(Default)]
struct Recorder {
    /// The functions being built, innermost last.
    open: Vec<(Asked, bool)>,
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

/// Stop, with what each function asked.
pub(super) fn stop() -> FxHashMap<FuncId, Asked> {
    RECORDING.set(false);
    ON.set(false);
    RECORDER.with_borrow_mut(std::mem::take).done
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
        let outer = ON.replace(true);
        RECORDER.with_borrow_mut(|r| r.open.push((Asked::default(), outer)));
    }
}

pub(super) fn leave(f: FuncId) {
    if recording() {
        RECORDER.with_borrow_mut(|r| {
            let (asked, outer) = r.open.pop().unwrap_or_default();
            ON.set(outer);
            // A function whose view loops are versioned later asks in two goes.
            let all = r.done.entry(f).or_default();
            all.questions.extend(asked.questions);
            all.told.extend(asked.told);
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

impl Drop for Apart {
    fn drop(&mut self) {
        if self.0 {
            RECORDER.with_borrow_mut(|r| {
                let (_, outer) = r.open.pop().unwrap_or_default();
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
    RECORDER.with_borrow_mut(|r| r.open.last_mut().map(|(a, _)| f(a)));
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
    note(|a| _ = a.questions.insert(q));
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
        r.open.last_mut().map(|(a, _)| a.told.insert((what, of)));
    });
}

/// The function being built names function `f`, which its symbol says: what it does with its
/// answers, not one of them.
#[inline(always)]
pub(super) fn called(f: FuncId) {
    if on() {
        note(|a| _ = a.told.insert(("callee", Said::Func(f))));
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
    note(|a| _ = a.told.insert((what, of)));
}

/// The function being built reads what no list of questions covers.
#[inline]
#[track_caller]
pub(super) fn own(why: &'static str) {
    if on() {
        let at = std::panic::Location::caller();
        note(|a| _ = a.own.get_or_insert((why, at)));
    }
}

/// What `find` finds, noted as the answer to `what` about `of`; how it was found isn't, nor what
/// that told: a function depends on the answer alone.
#[inline(always)]
pub(super) fn answer<T: Say>(what: &'static str, of: impl Say, find: impl FnOnce() -> T) -> T {
    answer_as(what, of, find, Say::say)
}

/// [`answer`] whose answer `say` spells.
#[inline(always)]
pub(super) fn answer_as<T>(
    what: &'static str,
    of: impl Say,
    find: impl FnOnce() -> T,
    say: impl FnOnce(&T) -> Said,
) -> T {
    // What finding it tells is told where it is asked first: whoever asks again tells it too.
    let found = {
        let _apart = on().then(apart);
        find()
    };
    asked(what, || of.say(), || say(&found));
    found
}

/// Whether global `d` is stored as static data, and then what it is made of.
pub(super) fn stored_def(d: DefId, stored: bool) -> Said {
    Said::List(
        (stored.then_some(Said::Content(d, true)))
            .into_iter()
            .collect(),
    )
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

    fn zz_said(&self, said: &Said, out: &mut String) -> bool {
        use std::fmt::Write as _;
        match said {
            Said::Unsaid => return false,
            Said::Agg(a) => out.push_str(&self.agg_text(*a)),
            Said::Func(f) => out.push_str(self.funcs.get(f.0 as usize).and_then(Option::as_ref).map_or("?", |f| &f.symbol)),
            Said::List(l) => { out.push('('); for s in l { if !self.zz_said(s, out) { return false; } out.push(','); } out.push(')'); }
            other => _ = write!(out, "{other:?}"),
        }
        true
    }

    pub(super) fn zz_compare(&mut self, asked: FxHashMap<FuncId, Asked>, prev: FxHashMap<String, u64>) -> FxHashMap<String, u64> {
        use std::hash::{Hash, Hasher};
        let times: FxHashMap<String, f64> = super::lower_profile::LAST.with(|l| l.borrow_mut().drain(..).map(|(s, d)| (s, d.as_secs_f64() * 1e3)).collect());
        let mut now = FxHashMap::default();
        // functions, ms: own, new, changed, same
        let mut why: std::collections::BTreeMap<&str, usize> = Default::default();
        let mut n = [0usize; 4]; let mut ms = [0f64; 4];
        for (f, a) in asked {
            let Some(func) = &self.funcs[f.0 as usize] else { continue };
            let sym = func.symbol.clone();
            let t = times.get(&sym).copied().unwrap_or(0.0);
            if let Some((w, _)) = a.own { *why.entry(w).or_default() += 1; }
            // What these read is the checked program's, the same in every pass.
            let mut own = a.own.is_some_and(|(w, _)| w.contains("counted types") || w.contains("so far") || w == "a shared body" || w == "fresh_closures" || w == "fn_shapes");
            let (declared, mut unsaid) = (own, 0);
            let mut sum = 0u64;
            for (what, of, is) in &a.questions {
                if super::keep::changing(what) { continue; }
                let mut text = format!("{what} ");
                if !self.zz_said(of, &mut text) { own = true; unsaid += 1; if !declared { *why.entry(what).or_default() += 1; } }
                text.push(':');
                if !self.zz_said(is, &mut text) { own = true; unsaid += 1; if !declared { *why.entry(what).or_default() += 1; } }
                let mut h = rustc_hash::FxHasher::default();
                text.hash(&mut h);
                sum = sum.wrapping_add(h.finish().wrapping_mul(0x9E3779B97F4A7C15) ^ h.finish().rotate_left(17));
            }
            let _ = unsaid;
            let i = if own { 0 } else { match prev.get(&sym) { None => 1, Some(p) if *p != sum => 2, _ => 3 } };
            n[i] += 1; ms[i] += t;
            if !own { now.insert(sym, sum); }
        }
        eprintln!("ZZ why own {why:?}");
        eprintln!("ZZ own {} ({:.0} ms), new {} ({:.0} ms), changed {} ({:.0} ms), same {} ({:.0} ms)", n[0], ms[0], n[1], ms[1], n[2], ms[2], n[3], ms[3]);
        now
    }

    /// [`FnAsked`] of each function of the pass.
    pub(super) fn said_by_functions(&mut self, asked: FxHashMap<FuncId, Asked>) -> Vec<FnAsked> {
        // For the test of the comparison: a question left out, which must show.
        let dropped = std::env::var("VELT_ASKED_DROP").ok();
        let mut all: Vec<_> = asked.into_iter().collect();
        all.sort_by_key(|(f, _)| f.0);
        let mut out = vec![];
        for (f, asked) in all {
            let Some(func) = &self.funcs[f.0 as usize] else {
                continue;
            };
            let symbol = func.symbol.clone();
            let mut own = asked
                .own
                .map(|(why, at)| format!("{why} at {}:{}", at.file(), at.line()));
            let mut questions: Vec<String> = (asked.questions.iter())
                .filter(|(what, ..)| Some(*what) != dropped.as_deref())
                .map(|(what, of, is)| {
                    let mut text = format!("{what} ");
                    let known = self.spell_said(of, &mut text);
                    text.push_str(": ");
                    if !(self.spell_said(is, &mut text) && known) {
                        own.get_or_insert_with(|| text.clone());
                    }
                    text
                })
                .collect();
            questions.sort();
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
            out.push(FnAsked {
                symbol,
                own,
                questions,
                told,
            });
        }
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

    /// A print of what sema says of `d`, its types and definitions by name.
    fn content(&self, d: DefId, body: bool) -> crate::fingerprint::Fingerprint {
        let text = match self.hir.def(d) {
            Def::Fn(f) if body => format!("{f:?}"),
            Def::Fn(f) => {
                // What the body does to each parameter is its callers' to know.
                let effects = |p: &velt_sema::hir::Param| {
                    (f.body.locals.get(p.local.0 as usize)).map(|l| (l.mutable, l.boxed, l.weak))
                };
                let effects: Vec<_> = f.params.iter().map(effects).collect();
                let sig = (&f.params, effects, f.ret, f.throws, f.self_ty, f.generics);
                let is = (f.is_async, f.is_generator, f.shares_captures);
                format!("{sig:?} {is:?} {:?}", f.captures)
            }
            d => format!("{d:?}"),
        };
        // `DefId(7)` and `TyId(7)` are this program's.
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("Id(") {
            let (before, after) = rest.split_at(at + 3);
            let end = after.find(')').unwrap_or(after.len());
            let n = after[..end].parse::<u32>().ok();
            match n {
                Some(n) if before.ends_with("DefId(") => {
                    out.push_str(before);
                    out.push_str(&self.spelled_def(DefId(n)));
                }
                Some(n) if before.ends_with("TyId(") => {
                    out.push_str(before);
                    out.push_str(&self.type_key(TyId(n)));
                }
                Some(_) if before.ends_with("FileId(") => out.push_str(before),
                _ => {
                    out.push_str(before);
                    out.push_str(&after[..end]);
                }
            }
            rest = &after[end..];
        }
        out.push_str(rest);
        if std::env::var_os("VELT_ASKED_HIR").is_some_and(|n| *n == *self.def_name(d)) && body {
            eprintln!("{out}");
        }
        crate::fingerprint::fingerprint(&out)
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
    fn spelled_def(&self, d: DefId) -> String {
        match self.hir.def(d) {
            Def::Global(g) => g.name.clone(),
            Def::ExternFn(f) => format!("extern {}", f.name),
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

    /// The size and fields of `agg`, those stored inline whole.
    fn agg_text(&self, agg: AggId) -> String {
        let a = &self.aggs[agg.0 as usize];
        let fields = a.fields.iter().map(|(t, at)| match t {
            Ty::Agg(i) => format!("{}@{at}", self.agg_text(*i)),
            t => format!("{t:?}@{at}"),
        });
        format!(
            "{{{}/{} {}}}",
            a.size,
            a.align,
            fields.collect::<Vec<_>>().join(" ")
        )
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
            Said::Agg(a) => out.push_str(&self.agg_text(*a)),
            Said::Content(d, body) => _ = write!(out, "{:032x}", self.content(*d, *body)),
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
