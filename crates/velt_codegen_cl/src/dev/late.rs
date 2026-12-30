//! Code that is made after the program started (docs/internals/design/hot-reload.md, "Code made behind the
//! program"). A start calls about a tenth of a large program's functions, and which ones the start before knows:
//! [`DevSession::load_called`] makes the code of those, and of the ones no slot stands for (`roles`), and
//! [`DevSession::make_rest`] the others', a piece at a time, while the program runs. A call of a function
//! without code waits for it ([`wait`]), and it goes before the others, with what it calls.
//!
//! The first piece defines every static of the program, and the others name those by their address: a type is
//! told by the address of its table, so there is one of each, as when all is made at once.
//!
//! **Other threads.** A piece is a module of its own, with memory of its own (`jit_memory`). Its code is written
//! while that memory can only be read and written; then it is made executable and no longer writable, before
//! `finalize_definitions` returns, which on aarch64 also cleans the caches for it, so that every core
//! fetches what was written (and no core has fetched anything from memory that was never code before). No page is ever writable and executable, so macOS needs no `MAP_JIT`, and
//! code that runs is never written: a trampoline and the stubs are complete before anything can call them, and stay
//! as they are. What changes is a slot, two words of data. Its code goes in first and its entry after that, both
//! with a release store; a call loads the entry and jumps to what it loaded, an address no thread can have before
//! the code there is finished. [`super::entry_stubs`]' `first_call` puts the code into the entry only where it
//! still finds itself there, so of a first call and a swap at one moment the swap stays, whichever is first.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{self, FuncId, Linkage};

use super::entry_stubs::{no_body, Words};
use super::facts;
use super::running::Running;
use super::{invalid, part, refresh, roles, version, DevSession, JitProgram, Statics};

/// The statements of a piece, about 0.1 s of work on four cores: a call that waits waits for the piece under way
/// and for its own.
const PIECE: usize = 40_000;
/// The most functions made at once for one that is waited for: it calls on, but not all it could.
const AHEAD: usize = 256;

/// So long after a piece that was waited for no other is begun. What a program does for the first time (it answers
/// a click) calls hundreds of new functions one after the other. Each is made in a few milliseconds, but behind a
/// piece nobody waits for it would take a hundred.
const NEXT: Duration = Duration::from_millis(50);

/// The slots of the functions that are waited for.
static WAITED_FOR: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// A piece is done.
static MADE: Condvar = Condvar::new();
/// A function is waited for.
static ASKED: Condvar = Condvar::new();

/// Takes the slots that are waited for. `more`: some were just now, so where there are none, some may follow
/// within [`NEXT`].
fn asked(more: bool) -> Vec<usize> {
    let mut slots = waited_for();
    if more {
        let waited = ASKED.wait_timeout_while(slots, NEXT, |slots| slots.is_empty());
        slots = waited.unwrap_or_else(PoisonError::into_inner).0;
    }
    std::mem::take(&mut *slots)
}

fn waited_for() -> std::sync::MutexGuard<'static, Vec<usize>> {
    WAITED_FOR.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What [`DevSession::make_rest`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rest {
    /// The functions whose code it made.
    pub functions: usize,
    /// Those of them that a call waited for, the callers that waited, and the longest that one did.
    pub waited_for: usize,
    pub waits: usize,
    pub longest: Duration,
}

/// Since the process started: the calls that waited, and the longest, in microseconds.
static WAITS: (AtomicUsize, AtomicU64) = (AtomicUsize::new(0), AtomicU64::new(0));

/// Until the function of `slot` has code.
pub(super) fn wait(slot: &Words) {
    let since = Instant::now();
    slot.called.store(1, Ordering::Release);
    let mut slots = waited_for();
    slots.push(std::ptr::from_ref(slot) as usize);
    ASKED.notify_one();
    while slot.code.load(Ordering::Acquire) == 0 {
        slots = MADE.wait(slots).unwrap_or_else(PoisonError::into_inner);
    }
    drop(slots);
    WAITS.0.fetch_add(1, Ordering::Relaxed);
    let took = u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX);
    WAITS.1.fetch_max(took, Ordering::Relaxed);
}

/// What is left to be made of the version that runs.
pub(super) struct Left {
    /// Of each function of the program: has it no code yet?
    left: Vec<bool>,
    /// The address of each static that the first piece defines, by index.
    statics: FxHashMap<usize, usize>,
}

/// The symbol a later piece imports static `i` of the program under.
const STATIC: &str = "velt_dev_static_";

/// Is static `s` the version's own, which its pieces share? (The others are the session's words and C's.)
fn is_own(s: &vir::StaticData) -> bool {
    s.mutable.is_none() && !s.c_global && s.linkage != Linkage::Import
}

/// The functions that reach the module state's block, which the program's first piece has.
fn reaches_state(symbol: &str) -> bool {
    let of = [
        "_Gmodule_state",
        "_Gmodule_state_process",
        "_Gmodule_block",
        "_Gmodule_ready",
    ];
    of.contains(&symbol)
}

/// std's functions that must never wait for code: the handlers of signals and faults, which run in the middle
/// of anything, also of [`wait`] and on the thread that makes the code, and the exit's flush of standard output, on
/// a thread that may be the last one. No start may have called them.
pub(crate) const NEVER_WAIT: [&str; 5] = [
    "std_sched_signal",
    "std_fs_mapped_bus_error",
    "std_heap_check_fault",
    "std_heap_check_exception",
    "std_stdout_flush_at_exit",
];

/// [`NEVER_WAIT`], and what they call by name. (They call nothing through a pointer. A handler of the program's
/// own may wait: which of the functions C calls are handlers isn't known, and all of them with what they call are
/// half as many again as a start needs.)
fn never_wait(program: &vir::Program) -> FxHashSet<usize> {
    let mut all: Vec<usize> = (program.funcs.iter().enumerate())
        .filter(|(_, f)| f.has_body() && NEVER_WAIT.contains(&f.symbol.as_str()))
        .map(|(i, _)| i)
        .collect();
    let mut seen: FxHashSet<usize> = all.iter().copied().collect();
    while let Some(i) = all.pop() {
        for (f, address) in facts::references(&program.funcs[i].whole()) {
            let f = f as usize;
            if !address && program.funcs[f].has_body() && seen.insert(f) {
                all.push(f);
            }
        }
    }
    seen
}

/// See [`DevSession::called`].
#[derive(Clone)]
pub struct Called(Arc<[(u64, &'static Words)]>);

impl Called {
    /// The functions called by now, each as [`called_as`] writes it.
    pub fn now(&self) -> Vec<u64> {
        let called = |w: &Words| w.called.load(Ordering::Acquire) != 0;
        self.0
            .iter()
            .filter(|(_, w)| called(w))
            .map(|(s, _)| *s)
            .collect()
    }
}

/// How [`Called`] names function `symbol`.
pub fn called_as(symbol: &str) -> u64 {
    velt_vir::tls::stable_id(symbol)
}

impl DevSession {
    /// The slot of `symbol`.
    #[cfg(test)]
    pub(crate) fn words(&self, symbol: &str) -> &'static Words {
        self.slots[symbol].0.words()
    }

    /// The functions the program has called so far, for [`Self::load_called`] of its next start. (Not those no
    /// slot stands for.)
    pub fn called(&self) -> Called {
        let slots = self
            .slots
            .iter()
            .map(|(s, (slot, _))| (called_as(s), slot.words()));
        Called(slots.collect())
    }

    /// [`Self::load_timed`] that makes the code of the functions `called` says the program will call first.
    /// The others' is made by [`Self::make_rest`], which has to be called while the program runs.
    pub fn load_called(
        &mut self,
        program: &vir::Program,
        called: impl Fn(&str) -> bool,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<JitProgram, String> {
        velt_vir::verify_tables(program).map_err(invalid)?;
        let goes_first =
            |s: &str| s == "velt_main" || roles::is_pinned(s) || reaches_state(s) || called(s);
        let never_wait = never_wait(program);
        let first: Vec<usize> = (program.funcs.iter().enumerate())
            .filter(|(i, f)| f.has_body() && (goes_first(&f.symbol) || never_wait.contains(i)))
            .map(|(i, _)| i)
            .collect();
        let main = *(first.iter())
            .find(|&&i| program.funcs[i].symbol == "velt_main")
            .ok_or("codegen: the program has no `velt_main`")?;
        let mut left: Vec<bool> = program.funcs.iter().map(vir::Function::has_body).collect();
        first.iter().for_each(|&i| left[i] = false);
        let externs = check(program, &first, jobs(true), crate::externs::used_by)?;
        let used = crate::externs::used_of(program, externs.into_iter().flatten());
        let own: Vec<usize> = (program.statics.iter().enumerate())
            .filter(|(_, s)| is_own(s))
            .map(|(i, _)| i)
            .collect();
        let define: FxHashSet<&str> =
            (first.iter().map(|&i| program.funcs[i].symbol.as_str())).collect();
        let made = self.piece(
            program,
            &define,
            (Some(used), &own),
            FxHashMap::default(),
            timings,
        )?;
        for f in program.funcs.iter().filter(|f| !f.has_body()) {
            if let Some((slot, _)) = self.slots.get(&f.symbol) {
                slot.starts_with(no_body as *const u8);
            }
        }
        self.rest = Some(Left {
            left,
            statics: made.statics,
        });
        let main = made.code[main].ok_or("ICE: `velt_main` was not compiled")?;
        Ok(JitProgram { main })
    }

    /// Is code left to be made ([`Self::make_rest`])?
    pub fn has_rest(&self) -> bool {
        self.rest.is_some()
    }

    /// Makes the code [`Self::load_called`] left, and what the next reload compares with. `program` is the one
    /// that was loaded.
    pub fn make_rest(&mut self, program: &vir::Program) -> Result<Rest, String> {
        let Some(mut rest) = self.rest.take() else {
            return Err("ICE: nothing is left to be made".into());
        };
        let (mut functions, mut waited) = (0, 0);
        let index: FxHashMap<usize, usize> = (program.funcs.iter().enumerate())
            .filter(|&(i, _)| rest.left[i])
            .filter_map(|(i, f)| Some((self.slots.get(&f.symbol)?.0.address(), i)))
            .collect();
        let (mut next, mut more) = (0, false);
        loop {
            let asked = asked(more);
            let asked = asked.iter().filter_map(|slot| index.get(slot).copied());
            let asked: Vec<usize> = asked.collect();
            let mut piece = with_callees(program, &rest.left, &asked);
            waited += asked.iter().filter(|&&i| rest.left[i]).count();
            more = !piece.is_empty();
            if piece.is_empty() {
                let mut size = 0;
                while size < PIECE && next < rest.left.len() {
                    if rest.left[next] {
                        piece.push(next);
                        size += statements(&program.funcs[next]);
                    }
                    next += 1;
                }
            }
            if piece.is_empty() {
                break;
            }
            functions += piece.len();
            piece.sort_unstable();
            self.make(program, &rest, &piece)?;
            piece.iter().for_each(|&i| rest.left[i] = false);
            // (Under the lock: a thread that has found no code yet is waiting by then.)
            let slots = waited_for();
            MADE.notify_all();
            drop(slots);
        }
        self.learn(program, &rest.statics);
        Ok(Rest {
            functions,
            waited_for: waited,
            waits: WAITS.0.load(Ordering::Relaxed),
            longest: Duration::from_micros(WAITS.1.load(Ordering::Relaxed)),
        })
    }

    /// Makes the code of the functions `piece` of `program`, by index in order.
    fn make(&mut self, program: &vir::Program, rest: &Left, piece: &[usize]) -> Result<(), String> {
        check(program, piece, jobs(false), |_| ())?;
        let part = part::of(program, piece);
        let define: FxHashSet<&str> =
            (piece.iter().map(|&i| program.funcs[i].symbol.as_str())).collect();
        let shared: FxHashMap<usize, (String, usize)> = (part.statics.iter())
            .filter_map(|(whole, &i)| {
                Some((i, (format!("{STATIC}{i}"), *rest.statics.get(whole)?)))
            })
            .collect();
        self.piece(&part.program, &define, (None, &[]), shared, &mut vec![])?;
        Ok(())
    }

    /// The code of the functions `define` of `program`, whose slots point at it from then on. `used`, `wanted`:
    /// the externs its code uses, if they are known, and the statics whose address the version says; `shared`:
    /// the statics it takes from the first piece, with their symbol and address.
    fn piece(
        &mut self,
        program: &vir::Program,
        define: &FxHashSet<&str>,
        (used, wanted): (Option<Vec<bool>>, &[usize]),
        shared: FxHashMap<usize, (String, usize)>,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<version::Version, String> {
        let first = used.is_some();
        let (names, new_slots) = self.names(program, define);
        let mut imports = self.imports(program, &names)?;
        imports.extend(self.tls_key_slots(program));
        imports.extend(self.static_atomic_words(program));
        imports.extend(shared.values().cloned());
        let shared = shared.into_iter().map(|(i, (name, _))| (i, name)).collect();
        let notes = self.notes()?.code(program);
        let inputs = version::Inputs {
            names: &names,
            imports: &imports,
            runtime: &self.runtime,
            first,
            jobs: jobs(first),
            debug_info: self.debug_info,
            shared_statics: &shared,
            wanted_statics: wanted,
            notes: &notes,
        };
        let made = version::compile(program, &inputs, used, timings)?;
        self.take_in(program, &made, new_slots)?;
        for (func, code) in program.funcs.iter().zip(&made.code) {
            if let (Some(code), Some((slot, _))) = (code, self.slots.get(&func.symbol)) {
                slot.starts_with(*code as *const u8);
            }
        }
        Ok(made)
    }

    /// The running version's facts, and the addresses that go by them, for the next one.
    fn learn(&mut self, program: &vir::Program, statics: &FxHashMap<usize, usize>) {
        let known = std::mem::take(&mut self.known);
        let (running, read) = match Running::read(program, known, |_, _| Ok(())) {
            Ok(read) => read,
            Err(errs) => unreachable!("ICE: no check, but {errs:?}"),
        };
        let own = Statics::of(&running.facts, Some);
        self.module_desc = own.desc.and_then(|d| statics.get(&d).copied());
        for (print, i) in own.tables {
            if let Some(&address) = statics.get(&i) {
                self.tables.insert(print, address);
            }
        }
        for (func, named) in program.funcs.iter().zip(read.positions) {
            let at = named.iter().filter_map(|i| statics.get(i).copied());
            self.positions.insert(func.symbol.clone(), at.collect());
        }
        (self.running, self.kept) = (Some(running), None);
        self.left_out = refresh::left_out(program);
    }
}

/// About how many statements `f` has.
fn statements(f: &vir::Function) -> usize {
    const BYTES: usize = 25;
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum::<usize>() + f.packed.bytes().len() / BYTES
}

/// The threads code is made on. Behind the program one core is left to the check of the version, which takes
/// longer, and which a save waits for.
fn jobs(first: bool) -> usize {
    let all = velt_vir::parallel::jobs();
    match first {
        true => all,
        false => (all - 1).max(1),
    }
}

/// Checks the functions `some` of `program` and gives what `of` says of each, on `jobs` threads.
fn check<R: Send>(
    program: &vir::Program,
    some: &[usize],
    jobs: usize,
    of: impl Fn(&vir::Function) -> R + Sync,
) -> Result<Vec<R>, String> {
    let parts = velt_vir::parallel::map_chunks(some, 32, 64, jobs, |_, some| {
        let checked = some.iter().map(|&i| {
            let f = program.funcs[i].whole();
            velt_vir::verify_function(program, FuncId(i as u32), &f)?;
            Ok(of(&f))
        });
        checked.collect::<Result<Vec<R>, Vec<String>>>()
    });
    let all: Result<Vec<Vec<R>>, Vec<String>> = parts.into_iter().collect();
    Ok(all.map_err(invalid)?.into_iter().flatten().collect())
}

/// The functions `asked` that are `left`, and those they name (they call them, or make closures of them)
/// and these name, up to [`AHEAD`].
fn with_callees(program: &vir::Program, left: &[bool], asked: &[usize]) -> Vec<usize> {
    let mut seen = FxHashSet::default();
    let mut all: Vec<usize> = (asked.iter().copied())
        .filter(|&i| left[i] && seen.insert(i))
        .collect();
    let mut at = 0;
    while at < all.len() && all.len() < AHEAD {
        for (f, _) in facts::references(&program.funcs[all[at]].whole()) {
            let f = f as usize;
            if left[f] && seen.insert(f) {
                all.push(f);
            }
        }
        at += 1;
    }
    all
}
