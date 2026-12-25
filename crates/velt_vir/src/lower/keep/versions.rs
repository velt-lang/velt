//! Functions an earlier build compiled ([`KeptFunctions`]) in place of lowering them again
//! (`LowerOptions::kept`), and what a build hands over of those it lowered ([`KeptAndMade`]).
//!
//! A version is found by the name of what the function is built for, and taken when all it asked
//! has the same answers here (take.rs). The program then has a stand-in for it: its symbol and
//! signature, and one block that names what its code does, never run and never compiled, so that
//! whatever walks the program finds what the function reaches.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};

use super::names::{get_bytes, get_text, put_bytes, Names};
use crate::lower::marks::Mark;
use crate::lower::record::{self, Records, Said, Say as _};
use crate::lower::{work_defs::work_def, Cx, FuncId, Work};
use crate::notes::FnNotes;
use crate::vir::{
    BasicBlock, Const, Extent, ExternFn, ExternId, Function, Inline, Linkage, Local, LocalDecl,
    Operand, ParamAttrs, Place, Rvalue, SrcLoc, StaticId, Stmt, Terminator, Ty,
};

/// The functions kept from earlier builds. Names, questions and answers are bytes
/// (`names.rs`) that mean the same in every program.
pub trait KeptFunctions {
    /// A pass of the lowering starts: what was answered before may have another answer.
    fn start_pass(&self);
    /// The version of `function` whose questions all get the answers it has, asking `ask` in the
    /// order they were asked, and none after the first that differs.
    fn find<'k>(
        &'k self,
        function: &[u8],
        ask: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>,
    ) -> Option<KeptVersion<'k>>;
}

/// A version of a function, found.
pub struct KeptVersion<'k> {
    /// The store's number for it.
    pub id: u32,
    pub told: Vec<&'k [u8]>,
    /// [`MadeFunction::head`].
    pub head: &'k [u8],
    /// [`MadeFunction::frame`], where it has one.
    pub frame: Option<&'k [u8]>,
    /// The statics its code names, by [`KeptAndMade::statics`]' names.
    pub statics: Vec<&'k [u8]>,
    /// [`MadeFunction::externs`].
    pub externs: Vec<ExternFn>,
}

/// What a lowering that was given kept functions leaves for code generation and for the store.
#[derive(Default)]
pub struct KeptAndMade {
    /// The functions taken, by symbol, with the store's number of their version.
    pub taken: Vec<(String, u32)>,
    /// Where the definitions of the functions taken and made are, by symbol.
    pub extents: Vec<(String, Extent)>,
    /// The functions lowered that another build may take.
    pub made: Vec<MadeFunction>,
    /// What [`MadeFunction`]s name by number.
    pub texts: Vec<Vec<u8>>,
    /// The questions with their answers, by the numbers of their texts.
    pub pairs: Vec<(u32, u32)>,
    /// The statics that code names by number, by a name that means the same in every program.
    pub statics: Vec<(StaticId, Vec<u8>)>,
    /// Why the others can't be, with how many.
    pub refused: BTreeMap<String, usize>,
}

/// A function that was lowered, for the store.
pub struct MadeFunction {
    pub symbol: String,
    /// What it is built for.
    pub function: Vec<u8>,
    /// Its questions with their answers ([`KeptAndMade::pairs`]), in the order asked.
    pub asked: Vec<u32>,
    pub told: Vec<u32>,
    /// Its symbol and signature.
    pub head: Vec<u8>,
    /// Of the poll function of an `async` function: its state, which whoever makes one asks for.
    /// Empty for any other.
    pub frame: Vec<u8>,
    /// The functions outside the program that it names, as lowered: what a program does outside
    /// itself is told by them.
    pub externs: Vec<ExternFn>,
}

/// The kept functions, as a pass takes them. An answer may need another function (the state of an
/// `async` function is known once its poll function is built), which is taken while the first is
/// still asked about: so nothing here is borrowed while a question is answered.
pub(in crate::lower) struct Keeper {
    from: std::sync::Arc<dyn KeptFunctions>,
    names: RefCell<Names>,
    /// What was read of what versions told, by where the store has it (a text is there once).
    told: RefCell<FxHashMap<(usize, usize), Option<Told>>>,
    /// The symbols that [`Told::Call`] numbers.
    symbols: RefCell<Vec<String>>,
    taken: RefCell<FxHashMap<FuncId, Taken>>,
    statics: RefCell<FxHashMap<Vec<u8>, StaticId>>,
    times: RefCell<Times>,
}

/// A fact that versions told, as read.
#[derive(Clone)]
enum Told {
    /// `calls`: the symbol's number.
    Call(u32),
    /// `names`: the static's kind and key.
    Name(Rc<(String, Said)>),
    /// The static of such a one, once it is there.
    Static(StaticId),
    Fact(Rc<(String, Said)>),
    /// One that says the same whoever tells it, and that this pass was told.
    Known,
}

/// The facts whose teller counts, or that a later one may overwrite: each function tells them.
const EACH: [&str; 3] = ["class_glue", "unique_param", "closure_parent"];

/// A function taken: the store's number of its version, and what its code calls (by number).
struct Taken {
    id: u32,
    calls: Vec<u32>,
    externs: Vec<ExternFn>,
}

/// How a pass went (`VELT_LOWER_PROFILE`).
#[derive(Default)]
struct Times {
    names: Duration,
    /// By kind of question: how many, and the time to read, answer and write. An answer that takes
    /// other functions has their time too.
    kinds: BTreeMap<String, (usize, [Duration; 3])>,
    telling: Duration,
    /// Why versions whose answers all fit so far were not taken, and how often.
    not_taken: BTreeMap<String, usize>,
    all: Duration,
    /// How many functions are being asked about, one in the other.
    deep: usize,
}

impl Keeper {
    pub(in crate::lower) fn new(cx: &Cx, from: std::sync::Arc<dyn KeptFunctions>) -> Keeper {
        let start = Instant::now();
        from.start_pass();
        let names = RefCell::new(Names::of(cx));
        let times = Times {
            names: start.elapsed(),
            ..Times::default()
        };
        Keeper {
            from,
            names,
            told: RefCell::default(),
            symbols: RefCell::default(),
            taken: RefCell::default(),
            statics: RefCell::default(),
            times: RefCell::new(times),
        }
    }

    /// The stand-in for `fid`, built for `work`, when a kept version of it fits; `None`: it is to
    /// be lowered.
    pub(in crate::lower) fn take(&self, cx: &mut Cx, fid: FuncId, work: &Work) -> Option<Function> {
        // What is asked here is no function's that happens to be built around this one.
        let _apart = record::apart();
        let start = Instant::now();
        self.times.borrow_mut().deep += 1;
        let taken = self.take_it(cx, fid, work);
        let times = &mut *self.times.borrow_mut();
        times.deep -= 1;
        if times.deep == 0 {
            times.all += start.elapsed();
        }
        taken
    }

    /// `of`, noted as why a version is not taken where it is `None`.
    fn or_note<T>(&self, of: Option<T>, why: &str, what: &str) -> Option<T> {
        if of.is_none() {
            let not_taken = &mut self.times.borrow_mut().not_taken;
            *not_taken.entry(format!("{why} {what}")).or_default() += 1;
        }
        of
    }

    fn take_it(&self, cx: &mut Cx, fid: FuncId, work: &Work) -> Option<Function> {
        let mut function = vec![];
        (self.names.borrow()).write(cx, &Said::Func(fid), &mut function)?;
        let found = (self.from).find(&function, &mut |question| self.answer(cx, question))?;
        let start = Instant::now();
        // Read whole before the first is told: a function that is lowered tells it itself.
        let mut told = Vec::with_capacity(found.told.len());
        for &text in &found.told {
            let at = (text.as_ptr() as usize, text.len());
            let known = self.told.borrow().get(&at).cloned();
            let fact = known.unwrap_or_else(|| {
                let fact = self.read_told(cx, text);
                self.told.borrow_mut().insert(at, fact.clone());
                fact
            });
            let kind = || String::from_utf8_lossy(&text[..text.len().min(24)]).into_owned();
            told.push((at, self.or_note(fact, "told", &kind())?));
        }
        let mut statics = Vec::with_capacity(found.statics.len());
        for &name in &found.statics {
            let known = self.statics.borrow().get(name).copied();
            let id = match known {
                Some(id) => id,
                None => {
                    let id = self.static_named(cx, name);
                    let id = self.or_note(id, "static", &String::from_utf8_lossy(name))?;
                    self.statics.borrow_mut().insert(name.to_vec(), id);
                    id
                }
            };
            statics.push(id);
        }
        let mut code = self.or_note(read_head(found.head), "head", "")?;
        let state = match (found.frame, work) {
            (Some(frame), Work::Poll(def, targs)) => {
                let frame = self.names.borrow_mut().read(cx, &mut &frame[..])?;
                Some(((*def, targs.clone()), super::frame::made(cx, fid, &frame)?))
            }
            (None, w) if !matches!(w, Work::Poll(..)) => None,
            _ => return None,
        };
        let (mut calls, mut lowered) = (vec![], vec![]);
        for (at, fact) in told {
            let known = match fact {
                Told::Call(symbol) => {
                    calls.push(symbol);
                    continue;
                }
                Told::Static(id) => {
                    lowered.push(id);
                    continue;
                }
                Told::Known => continue,
                Told::Name(of) => {
                    let id = self.or_note(cx.static_of(&of.0, &of.1), "names", &of.0)?;
                    lowered.push(id);
                    Told::Static(id)
                }
                Told::Fact(of) => {
                    self.or_note(cx.tell_again(fid, &of.0, &of.1), "tells", &of.0)?;
                    if EACH.contains(&of.0.as_str()) {
                        continue;
                    }
                    Told::Known
                }
            };
            self.told.borrow_mut().insert(at, Some(known));
        }
        if let Some((key, info)) = state {
            cx.asyncs.insert(key, info);
        }
        lowered.extend(statics);
        lowered.sort_unstable();
        lowered.dedup();
        stand_in(&mut code, lowered.into_iter().map(Const::Static).collect());
        if let Some(d) = work_def(work) {
            cx.note_isolates(d);
        }
        let taken = Taken {
            id: found.id,
            calls,
            externs: found.externs,
        };
        self.taken.borrow_mut().insert(fid, taken);
        self.times.borrow_mut().telling += start.elapsed();
        Some(code)
    }

    /// What a version told, `text`.
    fn read_told(&self, cx: &mut Cx, text: &[u8]) -> Option<Told> {
        let Said::List(of) = self.names.borrow_mut().read(cx, &mut &text[..])? else {
            return None;
        };
        let [Said::Text(what), of] = of.as_slice() else {
            return None;
        };
        Some(match of {
            Said::Text(symbol) if **what == *CALLS => {
                let symbols = &mut *self.symbols.borrow_mut();
                symbols.push(symbol.to_string());
                Told::Call(symbols.len() as u32 - 1)
            }
            Said::List(of) if **what == *NAMES => {
                let [Said::Text(kind), key] = of.as_slice() else {
                    return None;
                };
                Told::Name(Rc::new((kind.to_string(), key.clone())))
            }
            of => Told::Fact(Rc::new((what.to_string(), of.clone()))),
        })
    }

    /// The answer to `question` (what it asks, then about what) in this program.
    fn answer(&self, cx: &mut Cx, mut question: &[u8]) -> Option<Vec<u8>> {
        let what = get_text(&mut question)?;
        let start = Instant::now();
        let of = self.names.borrow_mut().read(cx, &mut question);
        let of = self.or_note(of, "asks", what)?;
        let read = Instant::now();
        let is = self.or_note(cx.ask_again(what, &of), "no answer", what)?;
        let asked = Instant::now();
        let mut out = vec![];
        let named = self.names.borrow().write(cx, &is, &mut out);
        let kinds = &mut self.times.borrow_mut().kinds;
        if !kinds.contains_key(what) {
            kinds.insert(what.to_string(), Default::default());
        }
        if let Some((n, times)) = kinds.get_mut(what) {
            *n += 1;
            times[0] += read - start;
            times[1] += asked - read;
            times[2] += asked.elapsed();
        }
        self.or_note(named, "answer without a name", what)?;
        Some(out)
    }

    /// The static of `name`, made here where nobody asked for it yet.
    fn static_named(&self, cx: &mut Cx, mut name: &[u8]) -> Option<StaticId> {
        let kind = get_text(&mut name)?;
        let key = self.names.borrow_mut().read(cx, &mut name)?;
        cx.static_of(kind, &key)
    }

    /// The stand-ins name what the functions called when they were lowered, now that every function
    /// is there.
    pub(in crate::lower) fn name_calls(&self, cx: &mut Cx) {
        let taken = self.taken.borrow();
        if taken.is_empty() {
            return;
        }
        let at: FxHashMap<&str, FuncId> = (cx.funcs.iter().enumerate())
            .filter_map(|(i, f)| Some((f.as_ref()?.symbol.as_str(), FuncId(i as u32))))
            .collect();
        // One the program doesn't have is found by whoever takes the code.
        let symbols = self.symbols.borrow();
        let at: Vec<Option<FuncId>> = (symbols.iter())
            .map(|s| at.get(s.as_str()).copied())
            .collect();
        let mut externs: Vec<(FuncId, ExternId)> = vec![];
        for (f, t) in taken.iter() {
            for e in &t.externs {
                let known = cx.extern_map.get(&e.symbol).copied();
                let id = known.unwrap_or_else(|| {
                    cx.externs.push(e.clone());
                    let id = ExternId(cx.externs.len() as u32 - 1);
                    cx.extern_map.insert(e.symbol.clone(), id);
                    id
                });
                externs.push((*f, id));
            }
        }
        for (f, e) in externs {
            if let Some(func) = &mut cx.funcs[f.0 as usize] {
                let to = Local(func.locals.len() as u32 - 1);
                let first = func.blocks.first_mut();
                first.map(|b| b.stmts.push(names(to, Const::Extern(e))));
            }
        }
        for (f, t) in taken.iter() {
            if let Some(func) = &mut cx.funcs[f.0 as usize] {
                let to = Local(func.locals.len() as u32 - 1);
                let calls = t.calls.iter().filter_map(|c| at[*c as usize]);
                let calls = calls.map(|f| names(to, Const::Func(f)));
                let first = func.blocks.first_mut();
                first.map(|b| b.stmts.extend(calls)).unwrap_or_default();
            }
        }
    }

    /// How the pass went (`VELT_LOWER_PROFILE`).
    pub(in crate::lower) fn report(&self, pass: usize, of: usize) {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let times = self.times.borrow();
        let sum = |i: usize| times.kinds.values().map(|(_, t)| t[i]).sum::<Duration>();
        eprintln!(
            "velt-lower: pass {pass} kept: {} of {of} functions taken, {} questions; {:.1} ms in all: {:.1} ms names read, {:.1} ms answers, {:.1} ms written, {:.1} ms telling; {:.1} ms names before",
            self.taken.borrow().len(),
            times.kinds.values().map(|(n, _)| n).sum::<usize>(),
            ms(times.all),
            ms(sum(0)),
            ms(sum(1)),
            ms(sum(2)),
            ms(times.telling),
            ms(times.names),
        );
        eprintln!("velt-lower: pass {pass} not taken: {:?}", times.not_taken);
        let mut kinds: Vec<_> = times.kinds.iter().collect();
        kinds.sort_by_key(|(_, (_, t))| std::cmp::Reverse(t.iter().sum::<Duration>()));
        for (what, (n, [read, ask, write])) in kinds.into_iter().take(16) {
            let (read, ask, write) = (ms(*read), ms(*ask), ms(*write));
            eprintln!("velt-lower:   {n:>6} {what}: {read:.1} ms read, {ask:.1} ms answered, {write:.1} ms written");
        }
    }

    /// What the last pass leaves, whose functions asked and told `records`.
    pub(in crate::lower) fn finish(&self, cx: &mut Cx, records: &Records) -> KeptAndMade {
        let mut out = KeptAndMade::default();
        let is_taken = self.taken.borrow();
        let mut taken: Vec<_> = is_taken.iter().map(|(f, t)| (*f, t.id)).collect();
        taken.sort_unstable_by_key(|(f, _)| f.0);
        for (f, id) in taken {
            let func = cx.funcs[f.0 as usize].as_ref();
            out.taken.extend(func.map(|f| (f.symbol.clone(), id)));
        }
        let start = Instant::now();
        let mut texts = Texts::default();
        let frames = super::frame::Frames::of(cx, records);
        let mut names = MarkNames {
            kinds: cx.static_keys(),
            used: FxHashSet::default(),
            files: FxHashMap::default(),
            frames,
            questions: vec![None; records.questions.len()],
            facts: vec![None; records.facts.len()],
        };
        let works = cx.works.take().unwrap_or_default();
        for (f, work) in &works {
            let extent = work_def(work).and_then(|d| cx.extent(d));
            if let (Some(e), Some(func)) = (extent, &cx.funcs[f.0 as usize]) {
                out.extents.push((func.symbol.clone(), e));
            }
        }
        cx.works = Some(works);
        for (f, own, questions, facts) in records.functions() {
            if is_taken.contains_key(&f) {
                continue;
            }
            let made = match own {
                Some(why) => Err(why.to_string()),
                None => self.made(cx, f, (records, questions, facts), &mut texts, &mut names),
            };
            match made {
                Ok(made) => out.made.push(made),
                Err(why) => *out.refused.entry(why).or_default() += 1,
            }
        }
        if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
            eprintln!(
                "velt-lower: {} functions for the store, {} texts, {} bytes, named in {:.1} ms",
                out.made.len(),
                texts.all.len(),
                texts.all.iter().map(Vec::len).sum::<usize>(),
                start.elapsed().as_secs_f64() * 1e3,
            );
        }
        (out.texts, out.pairs) = (texts.all, texts.pairs);
        out.statics = (self.statics.borrow().iter())
            .map(|(name, id)| (*id, name.clone()))
            .collect();
        for id in names.used {
            let Some((kind, key)) = names.kinds.get(&id) else {
                continue;
            };
            let mut name = vec![];
            put_bytes(kind.as_bytes(), &mut name);
            if self.names.borrow().write(cx, key, &mut name).is_some() {
                out.statics.push((id, name));
            }
        }
        out.statics.sort_unstable();
        out.statics.dedup();
        out
    }

    fn made(
        &self,
        cx: &Cx,
        f: FuncId,
        (records, questions, facts): (&Records, &[u32], &[u32]),
        texts: &mut Texts,
        names: &mut MarkNames,
    ) -> Result<MadeFunction, String> {
        let code = cx.funcs[f.0 as usize].as_ref().ok_or("not built")?;
        let own_names = self.names.borrow();
        let mut frame = vec![];
        if let Some(said) = names.frames.said(cx, f) {
            let said =
                said.ok_or_else(|| format!("a state that holds {}", names.frames.unsaid(cx, f)))?;
            (own_names.write(cx, &said, &mut frame)).ok_or("a state without a name")?;
        }
        let mut function = vec![];
        let named = own_names.write(cx, &Said::Func(f), &mut function);
        named.ok_or("the function has no name")?;
        let mut asked = Vec::with_capacity(questions.len());
        for &q in questions {
            let pair = names.questions[q as usize].get_or_insert_with(|| {
                let Mark { what, of, is, .. } = &records.questions[q as usize];
                let mut question = vec![];
                put_bytes(what.as_bytes(), &mut question);
                own_names.write(cx, of, &mut question)?;
                let mut answer = vec![];
                own_names.write(cx, is, &mut answer)?;
                let pair = (texts.add(question), texts.add(answer));
                texts.pairs.push(pair);
                Some(texts.pairs.len() as u32 - 1)
            });
            asked.push(pair.ok_or_else(|| {
                let Mark { what, of, is, .. } = &records.questions[q as usize];
                let of = Said::List(vec![of.clone(), is.clone()]);
                let why = own_names.unnamed(cx, &of);
                format!("no name in what `{what}` asks or answers: {why}")
            })?);
        }
        for file in files_named(cx, f, code, (records, questions, facts)) {
            let pair = *names.files.entry(file).or_insert_with(|| {
                let at = Said::At(Span::new(file, 0, 0));
                let mut question = vec![];
                put_bytes(b"file_text", &mut question);
                own_names.write(cx, &at, &mut question)?;
                let mut answer = vec![];
                own_names.write(cx, &cx.file_text(file), &mut answer)?;
                let pair = (texts.add(question), texts.add(answer));
                texts.pairs.push(pair);
                Some(texts.pairs.len() as u32 - 1)
            });
            asked.push(pair.ok_or("no name for a file")?);
        }
        let mut told = Vec::with_capacity(facts.len());
        for &t in facts {
            // Its frame says it.
            if records.facts[t as usize].what == "frame_is" {
                continue;
            }
            let text = names.facts[t as usize].get_or_insert_with(|| {
                let Mark { what, of, .. } = &records.facts[t as usize];
                let mut fact = vec![];
                let said = Said::List(vec![what.say(), of.clone()]);
                own_names.write(cx, &said, &mut fact)?;
                Some(texts.add(fact))
            });
            told.push(text.ok_or_else(|| {
                let Mark { what, of, .. } = &records.facts[t as usize];
                format!(
                    "no name in what `{what}` tells: {}",
                    own_names.unnamed(cx, of)
                )
            })?);
        }
        let (calls, externs, statics) = as_lowered(cx, code, &names.kinds);
        names.used.extend(statics.iter().copied());
        for s in statics {
            let (kind, key) = &names.kinds[&s];
            // Texts: they lead to nothing, and the finished code names those it has.
            if matches!(*kind, "string" | "shape") {
                continue;
            }
            let said = Said::List(vec![NAMES.say(), Said::List(vec![kind.say(), key.clone()])]);
            let mut fact = vec![];
            let named = own_names.write(cx, &said, &mut fact);
            named.ok_or_else(|| format!("a static without a name: {kind}"))?;
            told.push(texts.add(fact));
        }
        for symbol in calls {
            let said = Said::List(vec![CALLS.say(), symbol.say()]);
            let mut fact = vec![];
            own_names
                .write(cx, &said, &mut fact)
                .ok_or("a callee without a name")?;
            told.push(texts.add(fact));
        }
        Ok(MadeFunction {
            symbol: code.symbol.clone(),
            function,
            asked,
            told,
            head: write_head(code).ok_or("a signature of its own kind")?,
            frame,
            externs,
        })
    }
}

/// The names of a pass's marks, once a function that has them needs them; `Some(None)`: it has
/// none.
struct MarkNames {
    kinds: FxHashMap<StaticId, (&'static str, Said)>,
    /// Those of `kinds` that the functions made name.
    used: FxHashSet<StaticId>,
    /// The question of a file's text with its answer, by the file.
    files: FxHashMap<FileId, Option<u32>>,
    frames: super::frame::Frames,
    questions: Vec<Option<Option<u32>>>,
    facts: Vec<Option<Option<u32>>>,
}

/// The questions, answers and facts of a lowering as bytes, each once.
#[derive(Default)]
struct Texts {
    all: Vec<Vec<u8>>,
    pairs: Vec<(u32, u32)>,
    by_bytes: FxHashMap<Vec<u8>, u32>,
}

impl Texts {
    fn add(&mut self, text: Vec<u8>) -> u32 {
        if let Some(&known) = self.by_bytes.get(&text) {
            return known;
        }
        let n = self.all.len() as u32;
        self.all.push(text.clone());
        self.by_bytes.insert(text, n);
        n
    }
}

impl Cx<'_> {
    /// The text of `file`, by its fingerprint; std's is the same in every program.
    pub(super) fn file_text(&self, file: FileId) -> Said {
        let of = (self.locs.as_deref()).and_then(|l| l.text_of(file));
        of.map(|t| (t as u64, (t >> 64) as u64)).say()
    }
}

/// The files `f`, whose code is `code`, has places in that don't move with its definition: another
/// file's, and those of its own file outside the definition (`Cx::extent`), or that a question
/// names by their offset. Its version is right while their texts are the same. Not std's files.
fn files_named(
    cx: &Cx,
    f: FuncId,
    code: &Function,
    (records, questions, facts): (&Records, &[u32], &[u32]),
) -> Vec<FileId> {
    let Some(locs) = cx.locs.as_deref() else {
        return vec![];
    };
    let mut files: Vec<FileId> = vec![];
    let mut add = |file: FileId| {
        if !files.contains(&file) && !locs.is_std(Span::new(file, 0, 0)) {
            files.push(file);
        }
    };
    let work = cx.works.as_ref().and_then(|w| w.get(&f));
    let extent = work.and_then(work_def).and_then(|d| cx.extent(d));
    let moves = |at: &SrcLoc| {
        extent
            .is_some_and(|e| e.start.file == at.file && (e.start.line..=e.last).contains(&at.line))
    };
    let mut place = |at: &SrcLoc| {
        if !moves(at) && at.file != u32::MAX {
            add(FileId(at.file));
        }
    };
    code.locs.iter().flatten().flatten().for_each(&mut place);
    for d in code.locals.iter().filter_map(|l| l.debug.as_deref()) {
        place(&d.decl);
        d.end.iter().for_each(&mut place);
    }
    let notes = FnNotes::of(code);
    for s in &notes.statics {
        cx.statics[s.0 as usize].place.iter().for_each(&mut place);
    }
    // One whose name has the place of a call.
    let called = notes.functions().filter_map(|c| cx.works.as_ref()?.get(&c));
    for at in called.chain(work).filter_map(work_place) {
        add(FileId(at.file));
    }
    let questions = questions.iter().map(|q| &records.questions[*q as usize]);
    let facts = facts.iter().map(|t| &records.facts[*t as usize]);
    for mark in questions.chain(facts) {
        for said in [&mark.of, &mark.is] {
            said.each(&mut |s| {
                if let Said::At(at) = s {
                    // A file as a whole is at its start.
                    if (at.lo, at.hi) != (0, 0) {
                        add(at.file);
                    }
                }
            });
        }
    }
    files
}

/// The place in the name of a function built for `work`.
fn work_place(work: &Work) -> Option<SrcLoc> {
    let at = match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => return work_place(w),
        Work::Tracked(.., at) | Work::Frozen(.., Some(at), _) => at,
        _ => return None,
    };
    (at.file != u32::MAX).then_some(*at)
}

/// The scalar types a signature has (`Ty::Agg` is never in one).
const TYPES: [Ty; 14] = [
    Ty::I8,
    Ty::I16,
    Ty::I32,
    Ty::I64,
    Ty::U8,
    Ty::U16,
    Ty::U32,
    Ty::U64,
    Ty::F32,
    Ty::F64,
    Ty::Bool,
    Ty::Ptr,
    Ty::V128,
    Ty::Unit,
];

/// `f`'s symbol and signature, as [`read_head`] reads them; `None`: it is of a kind that is
/// lowered in every build (called from C, or for CPUs with an extension).
fn write_head(f: &Function) -> Option<Vec<u8>> {
    if f.c_abi.is_some() || f.target != crate::simd::ExtSet::NONE || f.linkage == Linkage::Import {
        return None;
    }
    let ty = |t: &Ty| TYPES.iter().position(|x| x == t).map(|at| at as u8);
    let mut out = vec![];
    put_bytes(f.symbol.as_bytes(), &mut out);
    let flags = [
        f.linkage == Linkage::Export,
        f.is_poll,
        f.cold,
        f.rare,
        f.stops_unwind,
        f.inline == Inline::Always,
        f.inline == Inline::Never,
        !f.param_attrs.is_empty(),
    ];
    let bits = flags.iter().enumerate();
    out.push(bits.fold(0, |all, (i, on)| all | u8::from(*on) << i));
    out.push(ty(&f.ret)?);
    let mut params = vec![];
    for (i, p) in f.params.iter().enumerate() {
        params.push(ty(p)?);
        let name = f.locals.get(i).and_then(|l| l.name.as_deref());
        put_bytes(name.unwrap_or("").as_bytes(), &mut params);
        if let Some(a) = f.param_attrs.get(i) {
            let flags = [a.noalias, a.readonly, a.frozen, a.nonnull];
            let bits = flags.iter().enumerate();
            params.push(bits.fold(0, |all, (i, on)| all | u8::from(*on) << i));
            params.extend(a.dereferenceable.to_le_bytes());
        }
    }
    put_bytes(&params, &mut out);
    Some(out)
}

/// The function of [`write_head`], without a block.
fn read_head(mut from: &[u8]) -> Option<Function> {
    let mut f = Function::new(
        get_text(&mut from)?.to_string(),
        vec![],
        Ty::Unit,
        Linkage::Internal,
    );
    let (&flags, rest) = from.split_first()?;
    let (&ret, mut rest) = rest.split_first()?;
    let has = |i: u8| flags & (1 << i) != 0;
    if has(0) {
        f.linkage = Linkage::Export;
    }
    (f.is_poll, f.cold, f.rare, f.stops_unwind) = (has(1), has(2), has(3), has(4));
    f.inline = match (has(5), has(6)) {
        (true, _) => Inline::Always,
        (_, true) => Inline::Never,
        _ => Inline::Default,
    };
    f.ret = *TYPES.get(usize::from(ret))?;
    let mut params = get_bytes(&mut rest)?;
    while let Some((&ty, after)) = params.split_first() {
        params = after;
        let ty = *TYPES.get(usize::from(ty))?;
        let name = get_text(&mut params)?;
        let name = (!name.is_empty()).then(|| name.to_string());
        f.params.push(ty);
        f.locals.push(LocalDecl::new(ty, name));
        if has(7) {
            let (&bits, after) = params.split_first()?;
            let (bytes, after) = after.split_first_chunk()?;
            params = after;
            let has = |i: u8| bits & (1 << i) != 0;
            f.param_attrs.push(ParamAttrs {
                noalias: has(0),
                readonly: has(1),
                frozen: has(2),
                nonnull: has(3),
                dereferenceable: u64::from_le_bytes(*bytes),
            });
        }
    }
    Some(f)
}

/// A fact beside those a function told: it calls, or takes the address of, the function of this
/// symbol.
const CALLS: &str = "calls";

/// Another: it names the static of this kind and key, which the finished code may not do any more.
const NAMES: &str = "names";

/// What `f`, as it is lowered, calls or takes the address of: the functions by symbol, and the
/// externs. Also through its constants; `kinds` are the statics that are no function's own, the
/// third.
fn as_lowered<'c>(
    cx: &'c Cx,
    f: &Function,
    kinds: &FxHashMap<StaticId, (&'static str, Said)>,
) -> (Vec<&'c str>, Vec<ExternFn>, Vec<StaticId>) {
    let mut work: Vec<Const> = FnNotes::of(f).constants().collect();
    let mut seen = FxHashSet::default();
    let (mut calls, mut externs, mut statics) = (vec![], vec![], vec![]);
    while let Some(c) = work.pop() {
        let new = match &c {
            Const::Func(f) => seen.insert((0, f.0)),
            Const::Extern(e) => seen.insert((1, e.0)),
            // A word there is one of leads nowhere, and kept code brings it.
            Const::Static(s) if cx.statics[s.0 as usize].mutable.is_some() => false,
            Const::Static(s) => seen.insert((2, s.0)),
            _ => false,
        };
        match c {
            _ if !new => {}
            Const::Func(f) => calls.extend(cx.funcs[f.0 as usize].as_ref().map(|f| &*f.symbol)),
            Const::Extern(e) => {
                let e = &cx.externs[e.0 as usize];
                if !crate::is_inline_extern(&e.symbol) {
                    externs.push(e.clone());
                }
            }
            Const::Static(s) if kinds.contains_key(&s) => statics.push(s),
            Const::Static(s) => {
                let of = &cx.statics[s.0 as usize].relocs;
                work.extend(of.iter().map(|(_, c)| c.clone()));
            }
            _ => {}
        }
    }
    calls.sort_unstable();
    externs.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    statics.sort_unstable();
    (calls, externs, statics)
}

fn names(to: Local, c: Const) -> Stmt {
    let value = Rvalue::Use(Operand::Const(c, Ty::Ptr));
    Stmt::Assign(Place::local(to), value)
}

/// Gives `f` the block that names what its code does, and never returns.
fn stand_in(f: &mut Function, of: Vec<Const>) {
    let to = Local(f.locals.len() as u32);
    f.locals.push(LocalDecl::new(Ty::Ptr, None));
    f.blocks = vec![BasicBlock {
        stmts: of.into_iter().map(|c| names(to, c)).collect(),
        term: Terminator::Unreachable,
    }];
}
