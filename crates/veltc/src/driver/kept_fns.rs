//! Functions compiled by earlier builds, taken in place of lowering and compiling them again
//! (#5249): the store's versions (`velt_build_cache::versions`) as lowering looks them up
//! (`velt_vir::KeptFunctions`) and as code generation takes them (`velt_codegen_cl::KeptCode`).
//!
//! Off without `VELT_KEPT_FUNCTIONS=1`. `VELT_KEPT_FROM_FIRST=1`: a program's first build leaves its
//! functions too, which its second one does otherwise.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use velt_build_cache::versions::{Answers, Kept, Numbered, Pair, Step, Text, VersionId, Writer};
use velt_build_cache::{Cache, Key};
use velt_codegen_cl::{CacheStats, Code, CodegenOptions, Extent, KeptCode};
use velt_vir::vir::{self, FuncId, StaticId};
use velt_vir::{
    Found, KeptAndMade, KeptFunctions, KeptVersion, LowerOptions, MadeFunction, PassEnd,
};

use super::kept_passed::{self, PASSED};
use super::{kept_check, kept_scope, units_key, Artifact, BuildError, BuildOptions, Session};

/// Of one build: from its load to its object.
pub struct Build {
    sources: Key,
    lowered: Option<Lowered>,
}

pub(super) struct Lowered {
    cache: &'static Cache,
    scope: Key,
    pub(super) store: Arc<Store>,
    pub(super) out: KeptAndMade,
    /// The functions this build inlines, which every build lowers.
    inlined: HashSet<String>,
    /// Those the optimizer finds trivial, which their callers' code depends on
    /// (`velt_opt::trivial_std`).
    trivial: HashSet<String>,
    /// What each function made passes others, and what its callers pass it, by symbol.
    pub(super) passes: HashMap<String, [Vec<u8>; 2]>,
}

/// What [`Lowered::extra`] has before the names of the statics.
pub(super) const EXTRA: usize = 5;

/// The versions of the build's scope.
pub(super) struct Store {
    pub(super) kept: Kept,
    answers: Mutex<Answers>,
    /// The versions found, by the number lowering has for each.
    pub(super) found: Mutex<Vec<VersionId>>,
    /// Which question had another answer than a version not taken, by its kind, and how often
    /// (`VELT_LOWER_PROFILE`).
    others: Option<Mutex<BTreeMap<String, usize>>>,
    /// The versions that are compared, not taken (kept_check.rs).
    check: Option<kept_check::Fits>,
    /// The functions whose mark was passed over (kept_marks.rs).
    pub(super) tried: Mutex<HashSet<Vec<u8>>>,
    /// The number of this build among those that met a mark.
    pub(super) build: std::sync::OnceLock<u64>,
    pub(super) cache: &'static Cache,
    pub(super) scope: Key,
}

impl Store {
    fn other(&self, id: VersionId, at: usize) {
        let Some(others) = &self.others else { return };
        let version = self.kept.version(id);
        let question = version.and_then(|v| Some(v.passes.first()?.asked.get(at)?.0));
        let kind = question.and_then(|q| q.get(1..=usize::from(*q.first()?)));
        let kind = String::from_utf8_lossy(kind.unwrap_or(b"damaged")).into_owned();
        if std::env::var_os("VELT_LOWER_EXCL").is_some() { eprintln!("why: {kind}"); }
        *lock(others).entry(kind).or_default() += 1;
    }

    /// Does `id` get the answers it has, `ask`ed in its order up to the first that differs? What its
    /// callers pass it is known later ([`KeptFunctions::unfit`]).
    pub(super) fn fits(
        &self,
        id: VersionId,
        ask: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>,
    ) -> bool {
        let mut at = 0;
        loop {
            // Not locked while a question is answered: that may look for other functions.
            let step = lock(&self.answers).step(&self.kept, id, 0, &mut at);
            match step {
                Step::Same => return true,
                Step::Other => {
                    self.other(id, at);
                    return false;
                }
                // The last one.
                Step::Ask(_, question) if question == PASSED => return true,
                Step::Ask(number, question) => match ask(question) {
                    Some(answer) => lock(&self.answers).answered(number, answer),
                    None => return false,
                },
            }
        }
    }

    /// `id` as lowering takes it.
    fn version(&self, id: VersionId) -> Option<KeptVersion<'_>> {
        let of = self.kept.outside(id)?;
        let extra = list(of.frame.unwrap_or_default())?;
        let [frame, externs, _trivial, _passes, _passed, statics @ ..] = extra.as_slice() else {
            return None;
        };
        let mut found = lock(&self.found);
        found.push(id);
        Some(KeptVersion {
            id: found.len() as u32 - 1,
            told: self.kept.told(id, 0)?,
            head: of.signature,
            frame: (!frame.is_empty()).then_some(frame),
            statics: statics.to_vec(),
            externs: velt_codegen_cl::externs_from_bytes(externs)?,
        })
    }
}

impl KeptFunctions for Store {
    fn start_pass(&self) {
        *lock(&self.answers) = Answers::new(&self.kept);
        lock(&self.found).clear();
        self.check.iter().for_each(|c| lock(c).clear());
    }

    fn find<'k>(
        &'k self,
        function: &[u8],
        ask: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>,
    ) -> Found<'k> {
        let mut never = false;
        if std::env::var_os("VELT_LOWER_EXCL").is_some() && self.kept.versions(function).into_iter().next().is_none() {
            eprintln!("why: no version");
        }
        for id in self.kept.versions(function) {
            if !self.fits(id, ask) {
                continue;
            }
            if self.is_mark(id) {
                never |= self.holds(function);
                continue;
            }
            if let Some(check) = &self.check {
                lock(check).insert(function.to_vec(), id);
                return Found::Nothing;
            }
            return self.version(id).map_or(Found::Nothing, Found::Version);
        }
        match never {
            true => Found::Never,
            false => Found::Nothing,
        }
    }

    fn unfit(&self, pass: &PassEnd) -> Vec<FuncId> {
        self.passed_others(pass)
    }
}

/// The symbols that two functions of `program` have. They are told apart by a number, in the order
/// this program made them (velt_vir `keys::disambiguate`): kept code can't say which it is, or
/// calls.
fn twice(program: &vir::Program) -> HashSet<String> {
    (program.funcs.iter())
        .filter_map(|f| Some(f.symbol.rsplit_once("$dup")?.0.to_string()))
        .collect()
}

/// `names` as one text: each after its length.
fn joined<'a>(names: impl Iterator<Item = &'a Vec<u8>>) -> Vec<u8> {
    let mut out = vec![];
    for name in names {
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(name);
    }
    out
}

/// The names of [`joined`].
pub(super) fn list(mut from: &[u8]) -> Option<Vec<&[u8]>> {
    let mut out = vec![];
    while !from.is_empty() {
        let (len, rest) = from.split_first_chunk()?;
        let (name, rest) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        out.push(name);
        from = rest;
    }
    Some(out)
}

/// The build can't go on with what it took: it starts over ([`start_over`]).
pub(super) fn failed(sess: &mut Session, why: String) -> BuildError {
    let error = BuildError::Ice(format!("kept functions: {why}"));
    sess.kept_failed = Some(why);
    error
}

/// Builds `opts` again without the store, whose versions of this program go: a user's build never
/// stops for what an earlier one left. `before`: the session's files and diagnostics from before
/// the build that stopped for `why`. `VELT_KEPT_STRICT=1`, for tests: it stops.
pub(super) fn start_over(
    sess: &mut Session,
    opts: &BuildOptions,
    before: (usize, usize),
    why: &str,
) -> Result<Artifact, BuildError> {
    if std::env::var_os("VELT_KEPT_STRICT").is_some() {
        return Err(BuildError::Ice(format!("kept functions: {why}")));
    }
    eprintln!("velt: built without the functions kept from earlier builds: {why}");
    if let Some((cache, scope)) = sess.kept_scope.take() {
        cache.drop_versions(&scope);
    }
    again(sess, opts, before)
}

/// The errors lowering found where functions were taken are found again by lowering all of them: a
/// kept one doesn't say where in the user's code it does what an error is about.
pub(super) fn errors_again(
    sess: &mut Session,
    opts: &BuildOptions,
    before: (usize, usize),
) -> Result<Artifact, BuildError> {
    if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
        eprintln!("velt: errors looked for again without kept functions");
    }
    again(sess, opts, before)
}

/// The build of `opts` once more, without the store.
fn again(
    sess: &mut Session,
    opts: &BuildOptions,
    before: (usize, usize),
) -> Result<Artifact, BuildError> {
    sess.kept_off = true;
    sess.sm.truncate(before.0);
    sess.diagnostics.truncate(before.1);
    sess.stubbed = false;
    sess.pending_kept = None;
    sess.turn = None;
    super::build_on_current_thread(sess, opts)
}

fn wanted() -> bool {
    let wanted = std::env::var_os("VELT_KEPT_FUNCTIONS").is_some_and(|v| v == "1");
    if wanted && !velt_vir::RECORDS_ASKED {
        eprintln!("velt: VELT_KEPT_FUNCTIONS does nothing: this compiler is built without the cargo feature `asked`");
    }
    wanted && velt_vir::RECORDS_ASKED
}

/// Whether the program just lowered takes or leaves functions.
pub(super) fn keeps(sess: &Session) -> bool {
    (sess.kept_fns.as_ref()).is_some_and(|b| b.lowered.is_some())
}

/// Whether the program just lowered took functions.
pub(super) fn took(sess: &Session) -> bool {
    let lowered = sess.kept_fns.as_ref().and_then(|b| b.lowered.as_ref());
    lowered.is_some_and(|l| !l.out.taken.is_empty())
}

/// Note what the build's scope is of, where it may take and leave functions.
pub(super) fn begin(sess: &mut Session, loaded: &velt_loader::Loaded) {
    sess.kept_fns = None;
    if wanted() && !sess.kept_off {
        let sources = units_key::std_sources(sess, loaded);
        sess.kept_fns = sources.map(|sources| Build {
            sources,
            lowered: None,
        });
    }
}

/// The versions the build of `opts`, which lowers with `lower`, may take.
pub(super) fn open(
    sess: &mut Session,
    opts: &BuildOptions,
    lower: &LowerOptions,
) -> Option<(Arc<Store>, Key, &'static Cache)> {
    let build = sess.kept_fns.as_ref()?;
    let settings = kept_scope::Settings::of(opts, lower)?;
    let cache = crate::build_cache::cache()?;
    let input = std::fs::canonicalize(&opts.input).ok()?;
    let scope = settings.program(&build.sources, &input.to_string_lossy());
    let t = Instant::now();
    let kept = cache.versions(&[scope]);
    if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
        eprintln!(
            "velt: {} kept versions read in {:?}",
            kept.len(),
            t.elapsed()
        );
    }
    // The first build of a program pays nothing: the next one records what functions ask.
    let from_first = std::env::var_os("VELT_KEPT_FROM_FIRST").is_some();
    if kept.is_empty() && !from_first && cache.count_build(&scope) == 0 {
        return None;
    }
    let answers = Mutex::new(Answers::new(&kept));
    let store = Store {
        kept,
        answers,
        found: Mutex::default(),
        others: std::env::var_os("VELT_LOWER_PROFILE").map(|_| Mutex::default()),
        check: kept_check::wanted(),
        tried: Mutex::default(),
        build: Default::default(),
        cache,
        scope,
    };
    sess.kept_scope = Some((cache, scope));
    Some((Arc::new(store), scope, cache))
}

/// Keep what lowering took and made, until the code is.
pub(super) fn lowered(
    sess: &mut Session,
    (store, scope, cache): (Arc<Store>, Key, &'static Cache),
    out: KeptAndMade,
) {
    if let Some(build) = &mut sess.kept_fns {
        build.lowered = Some(Lowered {
            cache,
            scope,
            store,
            out,
            inlined: HashSet::new(),
            trivial: HashSet::new(),
            passes: HashMap::new(),
        });
    }
}

/// The debug pipeline over a program with kept functions; `false`: it has none. An error when one of
/// them was needed whole: its stand-in is no code.
pub(super) fn optimize(
    sess: &mut Session,
    program: &mut vir::Program,
    times: &mut velt_opt::PassTimings,
) -> Result<bool, String> {
    let Some(l) = sess.kept_fns.as_mut().and_then(|b| b.lowered.as_mut()) else {
        return Ok(false);
    };
    let mut calls = velt_opt::KeptCalls::default();
    let found = lock(&l.store.found);
    for (symbol, n) in &l.out.taken {
        let of = (l.store.kept.outside(found[*n as usize])).unwrap_or_default();
        let extra = of.frame.and_then(list).unwrap_or_default();
        if extra.get(2).is_some_and(|t| !t.is_empty()) {
            calls.trivial.insert(symbol.clone());
        }
        let of = of
            .calls
            .into_iter()
            .map(|c| String::from_utf8_lossy(c).into_owned());
        calls.calls.insert(symbol.clone(), of.collect());
    }
    drop(found);
    // What the program does outside itself was asked of the stand-ins (`outside::reaches`); the
    // kept code brings the externs it uses, and `calls` are the functions it calls, without those
    // that went into it.
    let named: HashMap<&[u8], StaticId> = (l.out.statics.iter())
        .map(|(id, name)| (name.as_slice(), *id))
        .collect();
    let found = lock(&l.store.found);
    let taken: HashMap<&str, VersionId> = (l.out.taken.iter())
        .map(|(s, n)| (s.as_str(), found[*n as usize]))
        .collect();
    for f in &mut program.funcs {
        let Some(id) = taken.get(f.symbol.as_str()) else {
            continue;
        };
        let extra = l.store.kept.outside(*id).and_then(|of| list(of.frame?));
        let statics = extra.unwrap_or_default().into_iter().skip(EXTRA);
        let to = vir::Local(f.locals.len() as u32 - 1);
        for b in &mut f.blocks {
            b.stmts.retain(|s| !told_only(s));
            let ids = statics.clone().filter_map(|name| named.get(name));
            b.stmts.extend(ids.map(|id| {
                let value = vir::Operand::Const(vir::Const::Static(*id), vir::Ty::Ptr);
                vir::Stmt::Assign(vir::Place::local(to), vir::Rvalue::Use(value))
            }));
        }
    }
    drop((found, taken, named));
    let (passed, passes) = kept_passed::before_optimizing(l, program)?;
    l.passes = passes;
    let inlined = velt_opt::debug_inlined(&program.funcs, &calls);
    l.trivial = (program.funcs.iter())
        .filter(|f| velt_opt::trivial_std(f))
        .map(|f| f.symbol.clone())
        .collect();
    l.inlined = (program.funcs.iter().zip(inlined))
        .filter(|(_, inlined)| *inlined)
        .map(|(f, _)| f.symbol.clone())
        .collect();
    let into = velt_opt::optimize_debug_noting(program, &calls, passed, times);
    let inlined: HashSet<&str> = (into.iter())
        .flat_map(|(_, callees)| callees.iter().map(String::as_str))
        .collect();
    if let Some((symbol, _)) = (l.out.taken.iter()).find(|(s, _)| inlined.contains(s.as_str())) {
        return Err(format!("the kept function `{symbol}` was inlined"));
    }
    l.inlined.extend(inlined.into_iter().map(str::to_string));
    hand_on(&mut l.out, &into);
    Ok(true)
}

/// Does `s`, of a stand-in, name what its function named when it was lowered?
fn told_only(s: &vir::Stmt) -> bool {
    use vir::{Const, Operand, Rvalue, Stmt};
    let Stmt::Assign(_, Rvalue::Use(Operand::Const(c, _))) = s else {
        return false;
    };
    matches!(c, Const::Extern(_) | Const::Func(_) | Const::Static(_))
}

/// A caller's code depends on what each function inlined into it asked, and those inlined into
/// that one: their questions are the caller's too, after its own. One that is never kept makes the
/// caller so.
fn hand_on(out: &mut KeptAndMade, inlined: &[(String, Vec<String>)]) {
    let at: HashMap<&str, usize> = (out.made.iter().enumerate())
        .map(|(i, f)| (f.symbol.as_str(), i))
        .collect();
    let mut into: HashMap<&str, Vec<&str>> = HashMap::new();
    for (caller, callees) in inlined {
        into.entry(caller)
            .or_default()
            .extend(callees.iter().map(String::as_str));
    }
    let mut more: Vec<(usize, Option<Vec<u32>>)> = vec![];
    for (caller, callees) in &into {
        let Some(&caller_at) = at.get(caller) else {
            continue;
        };
        let mut asked = out.made[caller_at].asked.clone();
        let mut has: HashSet<u32> = asked.iter().copied().collect();
        let mut seen = HashSet::from([*caller]);
        // In the order they were inlined.
        let mut work: Vec<&str> = callees.iter().rev().copied().collect();
        let mut whole = true;
        while let Some(f) = work.pop() {
            if !seen.insert(f) {
                continue;
            }
            work.extend(into.get(f).into_iter().flatten().rev());
            match at.get(f) {
                Some(&f) => {
                    let more = out.made[f].asked.iter().copied();
                    asked.extend(more.filter(|q| has.insert(*q)));
                }
                None => whole = false,
            }
        }
        more.push((caller_at, whole.then_some(asked)));
    }
    let mut never = HashSet::new();
    for (i, asked) in more {
        match asked {
            Some(asked) => out.made[i].asked = asked,
            None => _ = never.insert(i),
        }
    }
    *(out.refused)
        .entry("one inlined is never kept".into())
        .or_default() += never.len();
    let mut i = 0;
    out.made.retain(|_| {
        i += 1;
        !never.contains(&(i - 1))
    });
}

/// The kept code of a program's functions, and the code made of the others.
struct Codes {
    has: Vec<Option<Code>>,
    extents: Vec<Option<Extent>>,
    wants: Vec<bool>,
    named: HashMap<Vec<u8>, StaticId>,
    names: HashMap<StaticId, Vec<u8>>,
    made: Mutex<Vec<(FuncId, Code)>>,
    refused: Mutex<BTreeMap<String, usize>>,
}

impl KeptCode for Codes {
    fn code(&self, func: FuncId) -> Option<&Code> {
        self.has.get(func.0 as usize)?.as_ref()
    }

    fn extent(&self, func: FuncId) -> Option<Extent> {
        *self.extents.get(func.0 as usize)?
    }

    fn table(&self, name: &[u8]) -> Option<StaticId> {
        self.named.get(name).copied()
    }

    fn wants(&self, func: FuncId) -> bool {
        self.wants.get(func.0 as usize) == Some(&true)
    }

    fn table_name(&self, table: StaticId) -> Option<Vec<u8>> {
        self.names.get(&table).cloned()
    }

    fn made(&self, func: FuncId, code: Result<Code, String>) {
        match code {
            Ok(code) => lock(&self.made).push((func, code)),
            Err(why) => *lock(&self.refused).entry(why).or_default() += 1,
        }
    }
}

pub(super) fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Compile `program`, taking the kept functions' code and leaving the others' for later builds;
/// `None`: this build does neither.
pub(super) fn emit(
    sess: &mut Session,
    program: &mut vir::Program,
    opts: &CodegenOptions,
    timings: &mut Vec<(&'static str, Duration)>,
) -> Option<Result<(Vec<u8>, CacheStats), String>> {
    let l = sess.kept_fns.take()?.lowered?;
    let done = l.emit(program, opts, timings, &mut sess.kept_writing);
    if let Err(why) = &done {
        sess.kept_failed = Some(why.clone());
    }
    Some(done)
}

impl Lowered {
    fn emit(
        self,
        program: &mut vir::Program,
        opts: &CodegenOptions,
        timings: &mut Vec<(&'static str, Duration)>,
        writing: &mut Option<std::thread::JoinHandle<Duration>>,
    ) -> Result<(Vec<u8>, CacheStats), String> {
        let start = Instant::now();
        let codes = self.codes(program)?;
        let read = start.elapsed();
        timings.push(("kept code read", read));
        let functions = crate::build_cache::Functions(self.cache);
        let done =
            velt_codegen_cl::emit_object_keeping(program, opts, Some(&functions), &codes, timings)?;
        if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
            eprintln!(
                "velt: {} functions: {} taken, {} left for later; not kept: {:?} {:?}",
                program.funcs.len(),
                codes.has.iter().flatten().count(),
                lock(&codes.made).len(),
                self.out.refused,
                lock(&codes.refused),
            );
        }
        if let Some(others) = &self.store.others {
            eprintln!("velt: versions with another answer to: {:?}", lock(others));
        }
        let made = std::mem::take(&mut *lock(&codes.made));
        let twice = twice(program);
        let of_two = |symbol: &str| {
            let first = symbol.rsplit_once("$dup").map_or(symbol, |s| s.0);
            twice.contains(first)
        };
        let made: Vec<_> = (made.into_iter())
            .map(|(f, code)| (program.funcs[f.0 as usize].symbol.clone(), code))
            .filter(|(symbol, code)| {
                twice.is_empty() || !of_two(symbol) && !code.callees().any(|(s, _)| of_two(s))
            })
            .collect();
        if let Some(fits) = &self.store.check {
            self.check(made, fits);
        } else {
            // Beside the link (`finish`): the next build needs them, this one doesn't.
            *writing = Some(std::thread::spawn(move || {
                let start = Instant::now();
                self.note_uses();
                if !(made.is_empty() && self.out.never.is_empty()) {
                    self.write(made);
                }
                start.elapsed()
            }));
        }
        Ok(done)
    }

    /// The code of the functions taken, read and checked.
    fn codes(&self, program: &vir::Program) -> Result<Codes, String> {
        let at: HashMap<&str, usize> = (program.funcs.iter().enumerate())
            .map(|(i, f)| (f.symbol.as_str(), i))
            .collect();
        // One the optimizer found unused is not in the program any more.
        let found = lock(&self.store.found);
        let taken: Vec<(usize, VersionId)> = (self.out.taken.iter())
            .filter_map(|(symbol, n)| Some((*at.get(symbol.as_str())?, found[*n as usize])))
            .collect();
        let ids: Vec<_> = taken.iter().map(|t| t.1).collect();
        let read = self.store.kept.codes(&ids);
        let each = taken
            .len()
            .div_ceil(velt_vir::parallel::jobs().max(1))
            .max(1);
        let one = |n: usize| {
            let f = &program.funcs[taken[n].0];
            let code = read.get(n).and_then(Code::from_bytes).ok_or("damaged");
            let code = code.map_err(|e| format!("kept code of `{}`: {e}", f.symbol))?;
            code.check()?;
            code.fits(program, f)
                .map_err(|e| format!("kept code of `{}`: {e}", f.symbol))?;
            Ok::<_, String>((taken[n].0, code))
        };
        let parts: Vec<Result<Vec<_>, String>> = std::thread::scope(|s| {
            let starts = (0..taken.len()).step_by(each);
            let threads: Vec<_> = starts
                .map(|from| {
                    let (one, to) = (&one, (from + each).min(taken.len()));
                    s.spawn(move || (from..to).map(one).collect())
                })
                .collect();
            let done = threads.into_iter().map(|t| t.join());
            done.map(|r| r.unwrap_or_else(|_| Err("ICE: reading kept code".into())))
                .collect()
        });
        let mut has = vec![];
        has.resize_with(program.funcs.len(), || None);
        for part in parts {
            for (i, code) in part? {
                has[i] = Some(code);
            }
        }
        // None is left in the store (`write`), but the second may be new.
        let twice = twice(program);
        if let Some(i) = (0..has.len())
            .find(|&i| has[i].is_some() && twice.contains(program.funcs[i].symbol.as_str()))
        {
            let symbol = &program.funcs[i].symbol;
            return Err(format!("another function has the symbol of `{symbol}`"));
        }
        // What the kept code calls is there, and called the same way.
        let mut shapes: HashMap<usize, u32> = HashMap::new();
        // A test has the callees of this name gone (`VELT_KEPT_SPOIL`, debug assertions only).
        let spoilt = std::env::var("VELT_KEPT_SPOIL").ok();
        let spoilt = spoilt.filter(|_| cfg!(debug_assertions));
        let gone = |symbol: &str| spoilt.as_ref().is_some_and(|s| symbol.contains(s.as_str()));
        for (i, code) in has.iter().enumerate() {
            for (symbol, shape) in code.iter().flat_map(Code::callees) {
                let there = |_: &&usize| !gone(symbol) && !twice.contains(symbol);
                let of = at.get(symbol).filter(there).map(|&f| {
                    let known = shapes.entry(f);
                    *known
                        .or_insert_with(|| velt_codegen_cl::call_shape(program, &program.funcs[f]))
                });
                if of != Some(shape) {
                    let by = &program.funcs[i].symbol;
                    let what = if of.is_some() {
                        "is called otherwise"
                    } else {
                        "is gone"
                    };
                    return Err(format!("kept code of `{by}`: `{symbol}` {what}"));
                }
            }
        }
        let made: HashSet<&str> = self.out.made.iter().map(|m| m.symbol.as_str()).collect();
        let wants = (program.funcs.iter())
            .map(|f| {
                let left = made.contains(f.symbol.as_str()) && !self.inlined.contains(&f.symbol);
                // Start-up code is made anew in every build.
                left && !f.baseline
            })
            .collect();
        let statics = &self.out.statics;
        let mut extents = vec![None; program.funcs.len()];
        for (symbol, e) in &self.out.extents {
            if let Some(&i) = at.get(symbol.as_str()) {
                extents[i] = Some(Extent {
                    start: e.start,
                    last: e.last,
                });
            }
        }
        Ok(Codes {
            has,
            extents,
            wants,
            named: statics.iter().map(|(s, n)| (n.clone(), *s)).collect(),
            names: statics.iter().map(|(s, n)| (*s, n.clone())).collect(),
            made: Mutex::default(),
            refused: Mutex::default(),
        })
    }

    /// What is kept of the function `made` beside its signature and code: its state, the externs
    /// it names, whether it is trivial, what it passes, what it is passed, and the names of its
    /// statics. `None`: an extern of a kind no native program has.
    pub(super) fn extra(&self, made: &MadeFunction, symbol: &str, code: &Code) -> Option<Vec<u8>> {
        let externs = velt_codegen_cl::externs_to_bytes(&made.externs)?;
        let trivial = vec![1; usize::from(self.trivial.contains(symbol))];
        let [passes, passed] = self.passes.get(symbol)?;
        let own = [&made.frame, &externs, &trivial, passes, passed];
        Some(joined(own.into_iter().chain(&code.tables)))
    }

    /// Note which versions were taken: those that no build takes go first when the store is full.
    /// `VELT_KEPT_LATER`: as a build so many minutes from now does.
    fn note_uses(&self) {
        let later = std::env::var("VELT_KEPT_LATER").ok();
        let later = later.and_then(|l| l.parse().ok()).unwrap_or(0);
        let found = lock(&self.store.found);
        let used: Vec<VersionId> = (self.out.taken.iter())
            .map(|(_, n)| found[*n as usize])
            .collect();
        (self.cache).note_uses(&self.store.kept, &used, later);
    }

    /// Leave the functions made, by symbol, for later builds.
    fn write(self, made: Vec<(String, Code)>) {
        let of: HashMap<&str, _> = (self.out.made.iter())
            .map(|m| (m.symbol.as_str(), m))
            .collect();
        let mut writer = Writer::new();
        let texts: Vec<Text> = self.out.texts.iter().map(|t| writer.text(t)).collect();
        let text = |n: &u32| texts[*n as usize];
        let pairs: Vec<Pair> = (self.out.pairs.iter())
            .map(|(q, a)| writer.pair(text(q), text(a)))
            .collect();
        for (symbol, code) in &made {
            let (Some(made), Some(bytes)) = (of.get(symbol.as_str()), code.to_bytes()) else {
                continue;
            };
            let mut asked: Vec<Pair> = made.asked.iter().map(|p| pairs[*p as usize]).collect();
            // Two versions may differ in this alone.
            if let Some([_, passed]) = self.passes.get(symbol).filter(|p| !p[1].is_empty()) {
                let passed = (writer.text(PASSED), writer.text(passed));
                asked.push(writer.pair(passed.0, passed.1));
            }
            let told: Vec<Text> = made.told.iter().map(text).collect();
            let calls: Vec<Text> = (code.callees())
                .map(|(s, _)| writer.text(s.as_bytes()))
                .collect();
            let Some(frame) = self.extra(made, symbol, code) else {
                continue;
            };
            let version = Numbered {
                function: writer.text(&made.function),
                asked: &asked,
                told: &told,
                calls: &calls,
                signature: writer.text(&made.head),
                frame: Some(writer.text(&frame)),
                code: &bytes,
            };
            writer.add_numbered(&version);
        }
        for mark in self.marked() {
            let asked: Vec<Pair> = mark.asked.iter().map(|p| pairs[*p as usize]).collect();
            let (function, signature) = (writer.text(&mark.function), writer.text(&[]));
            writer.add_numbered(&Numbered {
                function,
                asked: &asked,
                told: &[],
                calls: &[],
                signature,
                frame: None,
                code: &[],
            });
        }
        self.cache.keep_versions(&self.scope, &writer);
    }
}

/// Wait for what a build leaves for later ones ([`Lowered::write`]).
pub(super) fn finish(sess: &mut Session) {
    let Some(writing) = sess.kept_writing.take() else {
        return;
    };
    let start = Instant::now();
    let took = writing.join().unwrap_or_default();
    if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
        eprintln!(
            "velt: kept functions written in {took:?}, waited for {:?}",
            start.elapsed()
        );
    }
}
