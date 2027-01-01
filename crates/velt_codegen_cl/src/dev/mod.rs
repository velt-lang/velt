//! In-process JIT for `velt dev --host`, with hot swap (docs/internals/design/hot-reload.md, phases 2–3).
//!
//! A [`DevSession`] compiles VIR programs with Cranelift straight into executable memory,
//! through the same `build_module` as object files, so dev builds need no linker and no new
//! executable. Each version is its own `JITModule`, and loaded code is never freed during a
//! session: futures in flight keep running the code of the version that created them.
//!
//! - Every swappable function has a slot and a trampoline (`trampoline`): calls and function
//!   addresses go through the trampoline, so a swap is one atomic store per changed function.
//!   Pinned functions (`roles`: async `$poll`/`$drop`, handler `$init`, …) are referenced
//!   directly, by the code of their own version.
//! - [`DevSession::reload`] compares the new version with the running one per function key
//!   (`facts`, `velt_vir::fingerprint`, `classify`): either it compiles the changed functions into a new
//!   module and swaps them in, or it reports why the program must restart.
//! - Each version's unwind info is registered with the system (`unwind::jit_windows` on
//!   Windows x64, `unwind::jit_systemv` on macOS and Linux), so stack walks get through JIT
//!   frames; Windows arm64 has none yet.
//!
//! The allocator's functions (mimalloc's) and the words of std's process statics resolve through
//! the symbol table the host passes in (veltc's dev/process_statics.rs); kernel32's `Tls*` functions through `win_symbols` on Windows; C library
//! functions (`memcpy`, `fmod`, ...) through `c_symbols` on Unix (no
//! dynamic loader needed: a static musl `velt` has none) and the loaded CRT on Windows.

mod alike;
mod classify;
pub(crate) mod entry_stubs;
mod facts;
mod kept;
pub(crate) mod late;
mod left;
pub(crate) mod notes;
mod old_code;
mod outdated;
mod part;
pub(crate) mod positions;
mod refresh;
mod roles;
mod rounds;
mod running;
mod statics;
mod told;
mod trampoline;
mod version;
mod widening;
mod words;

pub use alike::Whole;
pub use facts::{reader, FunctionRead};
pub use late::{called_as, Called, Rest};
pub use refresh::Edited;

use rustc_hash::{FxHashMap, FxHashSet};
use std::time::Duration;

use velt_vir::fingerprint::Fingerprint;
use velt_vir::{vir, Changed};

use crate::module::DevFunction;
use classify::Decision;
use facts::Facts;
use running::Running;
use statics::{descriptor_functions, Statics};
use trampoline::Slot;

/// The symbol a version imports the running module state descriptor under (`Naming::Dev`).
const SHARED_MODULE_DESC: &str = "velt_dev_module_desc";

/// Whether each comparison made by what a session kept is made whole too, and must agree
/// (`VELT_DEV_VERIFY=1`: the tests of warm reloads).
fn verifies() -> bool {
    std::env::var("VELT_DEV_VERIFY").is_ok_and(|v| v == "1")
}

/// The start of the symbols a version imports earlier versions' tables under (`Naming::Dev`).
const SHARED_TABLE: &str = "velt_dev_table_";

/// A JIT session: the slots and trampolines of every version it loaded, and the facts of the
/// running version. What the loaded code runs on is never freed, also when the session is
/// dropped: the code's memory (cranelift keeps finalized memory), the slots, and the words below.
/// `velt dev` drops its session when the supervisor closes the reload channel, while the program
/// still finishes its requests.
pub struct DevSession {
    runtime: Vec<(String, usize)>,
    /// Swappable functions by key: slot and trampoline address.
    slots: FxHashMap<String, (Slot, usize)>,
    /// Old slots whose code may assume a narrower set of arguments (#7979).
    widening: FxHashSet<String>,
    /// Pinned functions by key: their newest code.
    pinned: FxHashMap<String, usize>,
    running: Option<Running>,
    /// What of the running version is still to be compiled ([`late`]).
    rest: Option<late::Left>,
    /// Indexes over the running version, to compare the next with by its changed functions alone
    /// ([`Self::keep_running`]).
    kept: Option<kept::Kept>,
    /// What was read of the first version's functions before it came ([`Self::knows`]).
    known: Vec<Option<FunctionRead>>,
    /// The facts in `running` are of a version that failed to compile after they were taken in.
    adrift: bool,
    /// The swaps so far, whose code stays.
    old_code: old_code::OldCode,
    /// What earlier versions had that the running one hasn't.
    left: left::Left,
    /// Register each version's line tables with debuggers (`debug_info::jit`).
    debug_info: bool,
    /// The slot of each `ThreadLocal`'s operating-system key, by its id (`velt_vir::tls`): one
    /// per constant for the whole session, which every version imports, so code of different
    /// versions reads and writes the same value. Never freed (code may use it until the end):
    /// leaked.
    tls_keys: FxHashMap<u64, &'static std::sync::atomic::AtomicU64>,
    /// The word of each static atomic, by its id (`vir::StaticData::mutable`): one per constant
    /// for the whole session, starting as the first version's value, which every version
    /// imports. Never freed: leaked, or the host's word where the symbol table defines its
    /// symbol (std's process statics: `static_atomic_words`).
    static_atomics: FxHashMap<u64, &'static std::sync::atomic::AtomicU64>,
    /// The address of the running version's module state descriptor, which the runtime keys
    /// its block by: a version whose module state has the same key imports it, so its code
    /// reads and writes the values the running code does (`classify::shares_module_state`).
    module_desc: Option<usize>,
    /// The initializers the last version that changed some runs over the block ([`refresh`]).
    record: Option<refresh::Record>,
    /// What the initializers read when they ran, from the first version on ([`notes`]).
    notes: Option<notes::Notes>,
    /// Of those, the slots that have no value yet, with their names.
    first: Vec<(u32, String)>,
    /// [`Self::restarts_behind`].
    restarts_behind: bool,
    /// The names of what the last reload runs again ([`Self::made_again`]).
    again: Vec<String>,
    /// The initializers of the running version ([`refresh`]).
    inits: refresh::Inits,
    /// The process's memory when a value in the block was first replaced, and now
    /// ([`Self::memory_is`]).
    replaced_from: Option<usize>,
    memory: Option<usize>,
    /// What the user edited of the next version ([`Self::edited_are`]).
    edited: Edited,
    /// The next reload is no edit ([`Self::same_sources`]).
    same_sources: bool,
    /// How long to wait after each function a reload puts in place ([`Self::pause_between`]).
    pause: Option<Duration>,
    /// The address of each table a version defined, by its contents (`Facts::tables`): a type's
    /// `any` table, an interface's, a class's. Code tells the type of a value by comparing the
    /// address of its table, and a value made by one version's code reaches another's (a request
    /// waiting while its program is edited), so a version uses the copy there is of every table
    /// that is the same, and defines only the others.
    tables: FxHashMap<Fingerprint, usize>,
    /// Per function, by key: the addresses of the positions its newest code names, in their order
    /// (`positions`).
    positions: FxHashMap<String, Vec<usize>>,
    /// What the program may ask of the closures swaps left ([`outdated`]).
    outdated: outdated::Outdated,
}

/// The module state of a version that is installed.
enum State {
    /// The running version's, as it is.
    Kept,
    /// The running version's, over which these slots' initializers run again.
    Over(Vec<u32>),
    /// Its own.
    New,
}

/// Which version [`DevSession::install`] brings.
enum Coming {
    /// The first, with what was read of it.
    First(facts::Read),
    /// A later one, with the functions whose slots go before the others' ([`widening::order`]).
    Later(Vec<usize>),
}

use roles::reaches_new_pinned;
pub(crate) use widening::store_order;

/// A word the loaded code reads and writes for the rest of the process, starting as `value`
/// (like a function's slot, `trampoline::Slot`).
fn leaked(value: u64) -> &'static std::sync::atomic::AtomicU64 {
    Box::leak(Box::new(std::sync::atomic::AtomicU64::new(value)))
}

/// The host's word at `address` (a static atomic of the host's, in the symbol table
/// [`DevSession::new`] takes), set to `value`.
fn hosted(address: usize, value: u64) -> &'static std::sync::atomic::AtomicU64 {
    // SAFETY: the host's symbol table names a process static's word by the address of a
    // word of the host's (veltc `dev/host.c`, a `uint64_t`), which lives for the process.
    let word = unsafe { &*(address as *const std::sync::atomic::AtomicU64) };
    word.store(value, std::sync::atomic::Ordering::Relaxed);
    word
}

/// A program loaded by [`DevSession::load`]: its code runs for the rest of the process, also
/// after its session is dropped.
#[derive(Clone, Copy, Debug)]
pub struct JitProgram {
    main: usize,
}

/// What [`DevSession::reload`] did with a new version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reload {
    /// The changed functions were swapped in: new calls run them.
    Swapped {
        /// How many functions were compiled and swapped in.
        functions: usize,
    },
    /// The program must restart to run the new version (nothing was changed); the reason.
    Restart(String),
}

impl DevSession {
    /// A session resolving `symbols` (name → address) for the generated code. A static atomic
    /// named by one of them (std's process statics, `velt_process_*`) is that `AtomicU64` of the
    /// host's, which must live for the process.
    pub fn new(symbols: &[(&str, *const u8)]) -> Self {
        DevSession {
            runtime: symbols
                .iter()
                .map(|(n, p)| (n.to_string(), *p as usize))
                .collect(),
            slots: FxHashMap::default(),
            widening: FxHashSet::default(),
            pinned: FxHashMap::default(),
            running: None,
            rest: None,
            kept: None,
            known: vec![],
            adrift: false,
            old_code: old_code::OldCode::default(),
            left: Default::default(),
            debug_info: true,
            tls_keys: FxHashMap::default(),
            static_atomics: FxHashMap::default(),
            module_desc: None,
            record: None,
            notes: None,
            first: vec![],
            restarts_behind: false,
            again: vec![],
            inits: refresh::Inits::default(),
            replaced_from: None,
            memory: None,
            edited: Edited::default(),
            same_sources: false,
            pause: None,
            tables: FxHashMap::default(),
            positions: FxHashMap::default(),
            outdated: Default::default(),
        }
    }

    /// Where a call of the running version's function `symbol` enters it: its trampoline when it
    /// is swappable, so a swap keeps the address, else its newest code. `None` when the running
    /// version compiled no such function.
    pub fn entry(&self, symbol: &str) -> Option<usize> {
        (self.slots.get(symbol).map(|&(_, trampoline)| trampoline))
            .or_else(|| self.pinned.get(symbol).copied())
    }

    /// Whether later versions describe their code to debuggers (on by default; macOS and
    /// Linux). Off saves building an in-memory ELF image with DWARF line tables per version.
    pub fn set_debug_info(&mut self, on: bool) {
        self.debug_info = on;
    }

    /// The bytes the swaps so far keep.
    #[cfg(test)]
    pub(crate) fn kept_by_swaps(&self) -> usize {
        self.old_code.bytes()
    }

    /// The program that is loaded next has had these of its functions read, by index ([`reader`]),
    /// and they are as they were then: no body is taken out for it again.
    pub fn knows(&mut self, known: Vec<Option<FunctionRead>>) {
        self.known = known;
    }

    /// Compile all of `program` for the host and make it the running version. The program must
    /// define `velt_main`. Compiled without Cranelift optimizations (fast compiles for the dev
    /// loop).
    pub fn load(&mut self, program: &vir::Program) -> Result<JitProgram, String> {
        self.load_timed(program, &mut vec![])
    }

    /// [`DevSession::load`], appending the time of its steps (`compile`, `finalize`, `unwind`,
    /// `debug info`) to `timings` (for `velt dev --timings`).
    pub fn load_timed(
        &mut self,
        program: &vir::Program,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<JitProgram, String> {
        let known = std::mem::take(&mut self.known);
        // Its functions are checked with their facts: a body is out once for both.
        velt_vir::verify_tables(program).map_err(invalid)?;
        let main_index = program
            .funcs
            .iter()
            .position(|f| f.symbol == "velt_main")
            .ok_or("codegen: the program has no `velt_main`")?;
        let all: FxHashSet<&str> = program.funcs.iter().map(|f| f.symbol.as_str()).collect();
        let (running, read) = Running::read(program, known, check(program)).map_err(invalid)?;
        let statics = Statics::of(&running.facts, Some);
        let coming = Coming::First(read);
        let code = self.install(program, (&all, coming), &statics, State::New, timings)?;
        (self.running, self.kept) = (Some(running), None);
        self.inits = refresh::Inits::of(program);
        let main = code[main_index].ok_or("ICE: `velt_main` was not compiled")?;
        Ok(JitProgram { main })
    }

    /// Bring the running program up to `program`: swap in its changed functions, or report why
    /// it needs a restart (the running code is then left as it is).
    pub fn reload(&mut self, program: &vir::Program) -> Result<Reload, String> {
        self.reload_timed(program, &mut vec![])
    }

    /// [`DevSession::reload`], appending the time of the steps of a swap to `timings` (as
    /// [`DevSession::load_timed`]; nothing when no code is compiled).
    pub fn reload_timed(
        &mut self,
        program: &vir::Program,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Reload, String> {
        self.reload_with(program, None, timings)
    }

    /// [`Self::reload_timed`] of a version whose functions other than `changed` are the running
    /// version's (`velt dev`'s spliced versions, verified by the caller): only those are compared
    /// and gathered again.
    pub fn reload_changed(
        &mut self,
        program: &vir::Program,
        changed: &Changed,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Reload, String> {
        self.reload_with(program, Some(changed), timings)
    }

    /// Get ready for [`Self::reload_changed`] of the next version: `program` is the running one.
    /// It goes over the whole program, so a caller does it once the running version is in
    /// place and nobody waits; without it the next reload does.
    pub fn keep_running(&mut self, program: &vir::Program) {
        if let (None, Some(running)) = (&self.kept, &mut self.running) {
            self.kept = running.keep(program);
        }
    }

    /// [`Self::reload_changed`] by what the session kept of the running version. `None`: it must be
    /// compared whole.
    fn reload_kept(
        &mut self,
        program: &vir::Program,
        changed: &Changed,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Option<Result<Reload, String>> {
        let mut kept = self.kept.take()?;
        let running = &mut self.running.as_mut()?.facts;
        let whole = verifies().then(|| running.clone());
        let start = std::time::Instant::now();
        let mut change = kept.change(running, program, changed, &self.left)?;
        if let Some(old) = &whole {
            let new = Facts::update(old, program, &changed.functions);
            let decision = self.left.classify(old, &new, false, &[]);
            assert_eq!(
                change.decision, decision,
                "ICE: a kept comparison decides otherwise"
            );
        }
        let mut keys = match std::mem::replace(&mut change.decision, Decision::Swap(vec![])) {
            Decision::Restart(reason) => return Some(Ok(Reload::Restart(reason))),
            Decision::Swap(keys) => keys,
        };
        let edits = change.functions(running);
        let inits = self.inits.but_for(program, &change.at());
        // (The program's descriptor is the running one's: `Kept::change`.)
        let block = running.module_state.clone();
        let state =
            match self.state_over((program, inits), (&edits, None), block.as_ref(), &mut keys) {
                Ok(state) => state,
                Err(reason) => return Some(Ok(Reload::Restart(reason))),
            };
        let running = &mut self.running.as_mut()?.facts;
        let defined = change.indices(running, &keys);
        let part = (!keys.is_empty()).then(|| part::of(program, &defined));
        let mut first = vec![];
        // Before the facts become this version's: one that isn't taken in is not what runs.
        if let Some(part) = &part {
            let new_desc = !matches!(state, State::Kept);
            first = match widening::order(
                &self.widening,
                &part.program,
                defined.len(),
                new_desc,
                |k| self.slots.contains_key(k),
            ) {
                Ok(order) => order,
                Err(why) => return Some(Ok(Reload::Restart(why))),
            };
            let known = |s: &str| {
                self.runtime.iter().any(|(name, _)| name == s)
                    || program.funcs.iter().any(|f| f.symbol == s)
            };
            if let Some(missing) = crate::c_libraries::missing_c_functions(&part.program, &known) {
                return Some(Err(missing));
            }
        }
        kept.apply(running, program, change);
        self.left.no_longer_taken(kept.no_longer_taken());
        if let Some(old) = &whole {
            let same = Facts::update(old, program, &changed.functions) == *running;
            assert!(same, "ICE: a kept comparison learns otherwise");
        }
        timings.push(("facts", start.elapsed()));
        if let Some(part) = part {
            let start = std::time::Instant::now();
            let desc = running.module_state.as_ref().map(|m| m.desc.0 as usize);
            let table = |(&i, &at): (&usize, &usize)| {
                let print = kept.static_print(i);
                (running.tables.get(&print) == Some(&i) && Some(i) != desc).then_some((print, at))
            };
            let statics = Statics {
                state: desc.is_some(),
                desc: desc.and_then(|d| part.statics.get(&d).copied()),
                tables: part.statics.iter().filter_map(table).collect(),
            };
            timings.push(("part", start.elapsed()));
            let define: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
            let coming = (&define, Coming::Later(first));
            let done = self.install(&part.program, coming, &statics, state, timings);
            if let Err(e) = done {
                self.adrift = true;
                return Some(Err(e));
            }
        }
        let compiled: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
        self.move_positions(program, Some(&changed.functions), &compiled);
        self.tell(keys.len());
        self.kept = Some(kept);
        Some(Ok(Reload::Swapped {
            functions: keys.len(),
        }))
    }

    fn reload_with(
        &mut self,
        program: &vir::Program,
        changed: Option<&Changed>,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Reload, String> {
        let known = std::mem::take(&mut self.known);
        // Said of this version alone, also where it isn't looked at.
        let same_sources = std::mem::take(&mut self.same_sources);
        if changed.is_none() {
            velt_vir::verify_tables(program).map_err(invalid)?;
        }
        let Some(running) = &self.running else {
            return Err("ICE: reload before load".into());
        };
        // Which functions changed was told of the program the session took to be the running one.
        let changed = changed.filter(|_| !running.is_another);
        if self.adrift {
            let reason = "an earlier version could not be compiled";
            return Ok(Reload::Restart(reason.into()));
        }
        self.again.clear();
        if let Some(name) = self.stopped() {
            return Ok(Reload::Restart(stopped_for(name)));
        }
        if let Some(reason) = self.old_code.full() {
            return Ok(Reload::Restart(reason));
        }
        if let Some(changed) = changed {
            if let Some(done) = self.reload_kept(program, changed, timings) {
                return done;
            }
        }
        self.kept = None;
        let Some(Running { facts: running, .. }) = &self.running else {
            return Err("ICE: reload before load".into());
        };
        let start = std::time::Instant::now();
        let next = match changed {
            Some(changed) => Running::update(running, program, &changed.functions),
            None => {
                Running::read(program, known, check(program))
                    .map_err(invalid)?
                    .0
            }
        };
        let facts = &next.facts;
        timings.push(("facts, whole", start.elapsed()));
        let share = classify::shares_module_state(running, facts);
        // Other slots in the block that runs.
        let more = (running.module_state.as_ref())
            .zip(facts.module_state.as_ref())
            .and_then(|(old, new)| old.takes(new));
        let edits = classify::changed_functions(running, facts);
        let same_sources = same_sources && (share || !classify::main_has_state(running, facts));
        let resigned = self.left.resigned(running, facts);
        let callers = left::callers(program, facts, &resigned);
        let decision = (self.left).classify(running, facts, same_sources, &callers);
        match decision {
            Decision::Restart(reason) => Ok(Reload::Restart(reason)),
            Decision::Swap(mut keys) => {
                let state = match share || more.is_some() {
                    // (A block of its own would leave the workers theirs.)
                    false
                        if running.module_state.is_some()
                            && (facts.module_state.as_ref())
                                .is_some_and(facts::ModuleState::copied) =>
                    {
                        return Ok(Reload::Restart(classify::COPIED.into()));
                    }
                    false => State::New,
                    true => match self.state_over(
                        (program, refresh::Inits::of(program)),
                        (&edits, more.as_deref()),
                        facts.module_state.as_ref(),
                        &mut keys,
                    ) {
                        Ok(state) => state,
                        Err(reason) => return Ok(Reload::Restart(reason)),
                    },
                };
                keys.retain(|k| !(same_sources && facts.main.contains(k)));
                // State::New also covers programs without any module state.
                let new_desc = facts.module_state.is_some() && !matches!(state, State::Kept);
                // Nothing compiled (e.g. only comments changed): no new module either.
                if !keys.is_empty() {
                    let define: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
                    let start = std::time::Instant::now();
                    let defined: Vec<usize> = (program.funcs.iter().enumerate())
                        .filter(|(_, f)| define.contains(f.symbol.as_str()))
                        .map(|(i, _)| i)
                        .collect();
                    let part = part::of(program, &defined);
                    let first = match widening::order(
                        &self.widening,
                        &part.program,
                        defined.len(),
                        new_desc,
                        |k| self.slots.contains_key(k) && !resigned.iter().any(|r| r == k),
                    ) {
                        Ok(order) => order,
                        Err(why) => return Ok(Reload::Restart(why)),
                    };
                    // What runs calls them by the slots they had, which are never freed.
                    resigned.iter().for_each(|k| _ = self.slots.remove(k));
                    let own = |i: usize| part.statics.get(&i).copied();
                    let statics = Statics::of(facts, own);
                    timings.push(("part", start.elapsed()));
                    let coming = (&define, Coming::Later(first));
                    self.install(&part.program, coming, &statics, state, timings)?;
                }
                let compiled: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
                self.move_positions(program, changed.map(|c| &c.functions[..]), &compiled);
                let before = self.running.replace(next);
                self.leaves(before);
                self.tell(keys.len());
                Ok(Reload::Swapped {
                    functions: keys.len(),
                })
            }
        }
    }

    /// Compile the functions of `program` (the whole one, or the part of it they name:
    /// [`part::of`]) in `define` as a new version and switch to them; `state`: its
    /// module state. Returns the code address of each defined function. The first version comes with what
    /// was read of it ([`Facts::read`]).
    fn install(
        &mut self,
        program: &vir::Program,
        (define, coming): (&FxHashSet<&str>, Coming),
        statics: &Statics,
        state: State,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Vec<Option<usize>>, String> {
        let (read, widened) = match coming {
            Coming::First(read) => (Some(read), None),
            Coming::Later(first) => (None, Some(first)),
        };
        let first = read.is_some();
        let (used, positions) = read.map(|r| (r.used, r.positions)).unzip();
        let (names, new_slots) = self.names(program, define);
        let mut imports = self.imports(program, &names)?;
        imports.extend(self.tls_key_slots(program));
        imports.extend(self.static_atomic_words(program));
        let desc = statics.desc;
        let mut shared: FxHashMap<usize, String> = FxHashMap::default();
        let share = matches!(state, State::Kept);
        if let (Some(desc), Some(address), true) = (desc, self.module_desc, share) {
            imports.push((SHARED_MODULE_DESC.to_string(), address));
            shared.insert(desc, SHARED_MODULE_DESC.to_string());
        }
        let own_desc = desc.filter(|d| !shared.contains_key(d));
        let mut own_tables: Vec<(Fingerprint, usize)> = vec![];
        for &(print, i) in &statics.tables {
            match self.tables.get(&print) {
                Some(&address) if !reaches_new_pinned(program, i, define) => {
                    let name = format!("{SHARED_TABLE}{i}");
                    imports.push((name.clone(), address));
                    shared.insert(i, name);
                }
                _ => own_tables.push((print, i)),
            }
        }
        let positions = positions.unwrap_or_else(|| {
            crate::bodies::each(&program.funcs, |f| {
                match define.contains(f.symbol.as_str()) {
                    true => positions::named(program, &f.whole()),
                    false => vec![],
                }
            })
        });
        let named: Vec<(&str, Vec<usize>)> = (program.funcs.iter().zip(positions))
            .map(|(f, positions)| (f.symbol.as_str(), positions))
            .filter(|(symbol, _)| define.contains(symbol))
            .collect();
        let wanted: Vec<usize> = own_desc
            .into_iter()
            .chain(own_tables.iter().map(|t| t.1))
            .chain(named.iter().flat_map(|(_, ids)| ids.iter().copied()))
            .collect();
        let notes = self.notes()?.code(program);
        let inputs = version::Inputs {
            names: &names,
            imports: &imports,
            runtime: &self.runtime,
            first,
            jobs: velt_vir::parallel::jobs(),
            debug_info: self.debug_info,
            shared_statics: &shared,
            wanted_statics: &wanted,
            notes: &notes,
        };
        let version = version::compile(program, &inputs, used, timings)?;
        if !first {
            self.old_code.add(version.bytes);
        }
        // A version with a descriptor of its own: it keys the block from now on.
        let before = self.module_desc;
        if !statics.state || own_desc.is_some() {
            self.module_desc = own_desc.and_then(|d| version.statics.get(&d).copied());
        }
        for (key, ids) in named {
            let at = ids.iter().filter_map(|i| version.statics.get(i).copied());
            self.positions.insert(key.to_string(), at.collect());
        }
        for (print, i) in own_tables {
            if let Some(&address) = version.statics.get(&i) {
                self.tables.insert(print, address);
            }
        }
        self.take_in(program, &version, new_slots)?;
        // The program finds what to run again before it reaches the new descriptor.
        let told = match (state, before, self.module_desc) {
            (State::Over(again), Some(before), Some(desc)) => {
                Some(self.run_again(&again, before, desc)?)
            }
            (State::New, _, desc) => {
                self.record = None;
                if let Some(notes) = self.notes.as_mut().filter(|_| !first) {
                    notes.all_again();
                }
                desc.filter(|_| !first).and_then(|d| self.own_block(d))
            }
            _ => None,
        };
        // Slots last: from here on, calls reach the new code.
        // Widening with a new descriptor was refused before compilation.
        let priority = own_desc.map_or_else(
            || widened.unwrap_or_default(),
            |d| descriptor_functions(program, d),
        );
        let order = store_order(&version.trampolines, &priority);
        self.put_in_place(program, &version.code, order, told, !first);
        for (func, code) in program.funcs.iter().zip(&version.code) {
            if code.is_some() && self.slots.contains_key(&func.symbol) {
                self.widening.remove(&func.symbol);
            }
        }
        let code = version.code.clone();
        Ok(code)
    }

    /// Takes in the entries of `version`, compiled of `program`: the code of its pinned functions, and the slots
    /// it made, with their trampolines.
    fn take_in(
        &mut self,
        program: &vir::Program,
        version: &version::Version,
        new_slots: Vec<Slot>,
    ) -> Result<(), String> {
        for (func, code) in program.funcs.iter().zip(&version.code) {
            if let (Some(code), true) = (code, roles::is_pinned(&func.symbol)) {
                self.pinned.insert(func.symbol.clone(), *code);
            }
        }
        let mut new_slots = new_slots.into_iter();
        for (func, trampoline) in program.funcs.iter().zip(&version.trampolines) {
            if let Some(trampoline) = trampoline {
                let slot = new_slots.next().ok_or("ICE: a trampoline without a slot")?;
                self.slots.insert(func.symbol.clone(), (slot, *trampoline));
            }
        }
        Ok(())
    }

    fn notes(&mut self) -> Result<&mut notes::Notes, String> {
        Ok(match &mut self.notes {
            Some(notes) => notes,
            none => none.insert(notes::Notes::new()?),
        })
    }

    /// How the version declares each function, plus the slots of the trampolines it defines
    /// (in function order).
    fn names(
        &self,
        program: &vir::Program,
        define: &FxHashSet<&str>,
    ) -> (Vec<DevFunction>, Vec<Slot>) {
        let mut slots = vec![];
        let names = program
            .funcs
            .iter()
            .map(|func| {
                let key = &func.symbol;
                let defined = define.contains(key.as_str());
                let library = crate::hook_libraries::defines(func).is_some();
                if library || roles::is_pinned(key) {
                    return DevFunction {
                        reference: key.clone(),
                        trampoline: None,
                        code: (defined && !library).then(|| key.clone()),
                    };
                }
                let trampoline = (!self.slots.contains_key(key)).then(|| {
                    let slot = Slot::new();
                    let code = slot.trampoline();
                    slots.push(slot);
                    code
                });
                DevFunction {
                    reference: key.clone(),
                    trampoline,
                    code: defined.then(|| format!("{key}$impl")),
                }
            })
            .collect();
        (names, slots)
    }

    /// Addresses of the references a version does not define: trampolines of existing keys and
    /// the newest code of pinned functions.
    fn imports(
        &self,
        program: &vir::Program,
        names: &[DevFunction],
    ) -> Result<Vec<(String, usize)>, String> {
        let mut imports = vec![];
        for (func, name) in program.funcs.iter().zip(names) {
            let local = name.trampoline.is_some() || name.code.as_ref() == Some(&name.reference);
            if local {
                continue;
            }
            let address = if let Some(at) = crate::hook_libraries::defines(func) {
                Some(at)
            } else if roles::is_pinned(&func.symbol) {
                self.pinned.get(&func.symbol).copied()
            } else {
                self.slots.get(&func.symbol).map(|(_, t)| *t)
            };
            let address =
                address.ok_or_else(|| format!("ICE: `{}` has no code to refer to", func.symbol))?;
            imports.push((name.reference.clone(), address));
        }
        Ok(imports)
    }
}

impl JitProgram {
    /// The program's `int32_t velt_main(void)`.
    pub fn main(&self) -> extern "C" fn() -> i32 {
        // SAFETY: `velt_main` is compiled with the C ABI signature `() -> i32` (rt_abi.md), and
        // the code stays mapped for the session's lifetime.
        unsafe { std::mem::transmute::<usize, extern "C" fn() -> i32>(self.main) }
    }
}

/// Why a program restarts that stands still ([`DevSession::stopped`]).
pub fn stopped_for(name: &str) -> String {
    format!("`{name}` threw when it was made for the first time")
}

/// The check of each function of `program`.
fn check(
    program: &vir::Program,
) -> impl Fn(usize, &vir::Function) -> Result<(), Vec<String>> + Sync + '_ {
    move |i, f| velt_vir::verify_function(program, vir::FuncId(i as u32), f)
}

fn invalid(errs: Vec<String>) -> String {
    format!("invalid VIR:\n  {}", errs.join("\n  "))
}
