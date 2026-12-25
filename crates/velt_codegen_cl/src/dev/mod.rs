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

mod classify;
mod facts;
mod kept;
mod part;
pub(crate) mod positions;
mod refresh;
mod roles;
mod told;
mod trampoline;
mod version;

use rustc_hash::{FxHashMap, FxHashSet};
use std::time::Duration;

use cranelift_jit::JITModule;
use velt_vir::fingerprint::Fingerprint;
use velt_vir::vir;

use crate::module::DevFunction;
use classify::Decision;
use facts::Facts;
use trampoline::Slot;

/// Swaps after which the host restarts to reclaim the memory of old versions.
const MAX_SWAPS: u32 = 200;

/// The symbol a version imports the running module state descriptor under (`Naming::Dev`).
const SHARED_MODULE_DESC: &str = "velt_dev_module_desc";

/// Whether each comparison made by what a session kept is made whole too, and must agree
/// (`VELT_DEV_VERIFY=1`: the tests of warm reloads).
fn verifies() -> bool {
    std::env::var("VELT_DEV_VERIFY").is_ok_and(|v| v == "1")
}

/// The start of the symbols a version imports earlier versions' tables under (`Naming::Dev`).
const SHARED_TABLE: &str = "velt_dev_table_";

/// A JIT session: owns every version it loaded, the slots and trampolines, and the facts of the
/// running version. What the loaded code runs on is never freed, also when the session is
/// dropped: the code's memory (cranelift keeps finalized memory), the slots, and the words below.
/// `velt dev` drops its session when the supervisor closes the reload channel, while the program
/// still finishes its requests.
pub struct DevSession {
    runtime: Vec<(String, usize)>,
    versions: Vec<JITModule>,
    /// Swappable functions by key: slot and trampoline address.
    slots: FxHashMap<String, (Slot, usize)>,
    /// Pinned functions by key: their newest code.
    pinned: FxHashMap<String, usize>,
    running: Option<Facts>,
    /// Indexes over the running version, to compare the next with by its changed functions alone
    /// ([`Self::keep_running`]).
    kept: Option<kept::Kept>,
    swaps: u32,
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
    /// The names of what the last reload runs again ([`Self::made_again`]).
    again: Vec<String>,
    /// The process's memory when a value in the block was first replaced, and now
    /// ([`Self::memory_is`]).
    replaced_from: Option<usize>,
    memory: Option<usize>,
    /// The functions whose own text the next version changes ([`Self::edited_are`]).
    edited: Vec<String>,
    /// The address of each table a version defined, by its contents (`Facts::tables`): a type's
    /// `any` table, an interface's, a class's. Code tells the type of a value by comparing the
    /// address of its table, and a value made by one version's code reaches another's (a request
    /// waiting while its program is edited), so a version uses the copy there is of every table
    /// that is the same, and defines only the others.
    tables: FxHashMap<Fingerprint, usize>,
    /// Per function, by key: the addresses of the positions its newest code names, in their order
    /// (`positions`).
    positions: FxHashMap<String, Vec<usize>>,
}

/// How much the process may grow while initializers run again, whose old values are kept (std's
/// module_blocks.velt `takeOver`): beyond it the program restarts, which gives them back.
const REPLACED_LIMIT: usize = 512 << 20;

/// The module state of a version that is installed.
enum State {
    /// The running version's, as it is.
    Kept,
    /// The running version's, over which these slots' initializers run again.
    Over(Vec<u32>),
    /// Its own.
    New,
}

/// The order in which a version's slots are switched to its code (function indices; a store
/// releases the ones before it). New keys first: only new code calls them, and once an existing
/// slot points to new code, running threads may call a new key through it at once (#880: a new
/// function's empty slot crashed a request that ran its new caller). Then the functions the
/// version's own module state descriptor points at (`desc_funcs`: its `init`, `drop` and
/// `rest`), which the descriptor reaches through their slots: a request that runs a new user of
/// the block before them makes the new block, and the runtime initializes it once, with the
/// code those slots hold (#2811: the old initializers, so a changed initial value was lost for
/// good). The other existing keys last.
pub(crate) fn store_order(trampolines: &[Option<usize>], desc_funcs: &[usize]) -> Vec<usize> {
    let all = 0..trampolines.len();
    let new = all.clone().filter(|&i| trampolines[i].is_some());
    let desc = desc_funcs
        .iter()
        .copied()
        .filter(|&i| trampolines.get(i) == Some(&None));
    let rest = all.filter(|i| trampolines[*i].is_none() && !desc_funcs.contains(i));
    new.chain(desc).chain(rest).collect()
}

/// Does static `i` of `program` point, itself or through the statics it points at, at a pinned
/// function in `define`? An earlier version's copy points at that one's code.
fn reaches_new_pinned(program: &vir::Program, i: usize, define: &FxHashSet<&str>) -> bool {
    let mut seen = FxHashSet::default();
    let mut todo = vec![i];
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        for (_, target) in program.statics.get(i).map_or(&[][..], |s| &s.relocs[..]) {
            match target {
                vir::Const::Static(s) => todo.push(s.0 as usize),
                vir::Const::Func(f) => {
                    let symbol = program.funcs.get(f.0 as usize).map(|f| f.symbol.as_str());
                    if symbol.is_some_and(|s| roles::is_pinned(s) && define.contains(s)) {
                        return true;
                    }
                }
                _ => {}
            }
        }
    }
    false
}

/// The statics of a program, or of a part of one, that a version may take from an earlier one, by
/// their index there.
struct Statics {
    /// The program has module state, and its descriptor (`None` too in a part that doesn't name it).
    state: bool,
    desc: Option<usize>,
    /// The tables that code may tell apart by address, by contents (`Facts::tables`).
    tables: Vec<(Fingerprint, usize)>,
}

impl Statics {
    /// Those of the version whose facts are `facts`, which `index` numbers from the whole
    /// program's indices.
    fn of(facts: &Facts, index: impl Fn(usize) -> Option<usize>) -> Statics {
        let desc = facts.module_state.as_ref().map(|m| m.desc.0 as usize);
        let tables = (facts.tables.iter())
            .filter(|(_, &i)| Some(i) != desc)
            .filter_map(|(&print, &i)| Some((print, index(i)?)));
        Statics {
            tables: tables.collect(),
            state: desc.is_some(),
            desc: desc.and_then(&index),
        }
    }
}

/// The functions the module state descriptor `desc` (a static of `program`) points at.
fn descriptor_functions(program: &vir::Program, desc: usize) -> Vec<usize> {
    let relocs = program.statics.get(desc).map_or(&[][..], |s| &s.relocs[..]);
    (relocs.iter())
        .filter_map(|(_, target)| match target {
            vir::Const::Func(f) => Some(f.0 as usize),
            _ => None,
        })
        .collect()
}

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
            versions: vec![],
            slots: FxHashMap::default(),
            pinned: FxHashMap::default(),
            running: None,
            kept: None,
            swaps: 0,
            debug_info: true,
            tls_keys: FxHashMap::default(),
            static_atomics: FxHashMap::default(),
            module_desc: None,
            record: None,
            again: vec![],
            replaced_from: None,
            memory: None,
            edited: vec![],
            tables: FxHashMap::default(),
            positions: FxHashMap::default(),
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
        verify(program)?;
        let main_index = program
            .funcs
            .iter()
            .position(|f| f.symbol == "velt_main")
            .ok_or("codegen: the program has no `velt_main`")?;
        let all: FxHashSet<&str> = program.funcs.iter().map(|f| f.symbol.as_str()).collect();
        let facts = Facts::of(program);
        let statics = Statics::of(&facts, Some);
        let code = self.install(program, &all, true, &statics, State::New, timings)?;
        self.running = Some(facts);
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
        changed: &[usize],
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Reload, String> {
        self.reload_with(program, Some(changed), timings)
    }

    /// Get ready for [`Self::reload_changed`] of the next version: `program` is the running one.
    /// It goes over the whole program, so a caller does it once the running version is in
    /// place and nobody waits; without it the next reload does.
    pub fn keep_running(&mut self, program: &vir::Program) {
        if let (None, Some(running)) = (&self.kept, &self.running) {
            self.kept = Some(kept::Kept::of(program, running));
        }
    }

    /// The names of the module-level values the last reload made again, for the user.
    pub fn made_again(&self) -> &[String] {
        &self.again
    }

    /// The process's memory now, in bytes: said before a reload, so that the values module-level
    /// initializers replace, which are never freed, are bounded ([`REPLACED_LIMIT`]).
    pub fn memory_is(&mut self, bytes: usize) {
        self.memory = Some(bytes);
    }

    /// The functions whose own text the next version changes (`greet`, `User.greet`), said before
    /// its reload. An initializer that ran one keeps its value; one that ran a function changed in
    /// any other way, by a constant it uses, runs again.
    pub fn edited_are(&mut self, functions: Vec<String>) {
        self.edited = functions;
    }

    /// What the version `program`, which compiles `keys`, has the running one's block and other
    /// initializers of the slots `changed`, does with it: `Err` says why it must restart. `keys` get what the block is reached through when
    /// an initializer runs again.
    fn state_over(
        &mut self,
        program: &vir::Program,
        changed: &[String],
        users: &[String],
        keys: &mut Vec<String>,
    ) -> Result<State, String> {
        let edited = std::mem::take(&mut self.edited);
        let used = |k: &&String| refresh::slot_of(k).is_none() && !refresh::is_of(k, &edited);
        let ran: FxHashSet<&str> = changed.iter().filter(used).map(|k| &**k).collect();
        let changed: Vec<u32> = changed.iter().filter_map(|k| refresh::slot_of(k)).collect();
        let waiting = !changed.is_empty();
        let open = self.record.as_ref().map_or(vec![], |r| r.open(waiting));
        if changed.is_empty() && open.is_empty() && ran.is_empty() {
            return Ok(State::Kept);
        }
        let from = [changed, open].concat();
        let again = refresh::Readers::new(program).again(&from, &ran);
        if again.is_empty() {
            return Ok(State::Kept);
        }
        let names = refresh::names(program, &again);
        if let Some(name) = names.iter().find(|n| n.starts_with('<')) {
            return Err(format!("{} would run again", name.trim_matches(['<', '>'])));
        }
        if let Some(now) = self.memory {
            let first = *self.replaced_from.get_or_insert(now);
            if now > first.saturating_add(REPLACED_LIMIT) {
                return Err("reclaiming the memory of replaced module-level values".into());
            }
        }
        keys.extend(
            users
                .iter()
                .filter(|u| !keys.contains(u))
                .cloned()
                .collect::<Vec<_>>(),
        );
        keys.sort();
        self.again = names;
        Ok(State::Over(again))
    }

    /// [`Self::reload_changed`] by what the session kept of the running version. `None`: it must be
    /// compared whole.
    fn reload_kept(
        &mut self,
        program: &vir::Program,
        changed: &[usize],
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Option<Result<Reload, String>> {
        let mut kept = self.kept.take()?;
        let running = self.running.as_mut()?;
        let whole = verifies().then(|| running.clone());
        let start = std::time::Instant::now();
        let mut change = kept.change(running, program, changed)?;
        if let Some(old) = &whole {
            let new = Facts::update(old, program, changed);
            let decision = classify::classify(old, &new);
            assert_eq!(
                change.decision, decision,
                "ICE: a kept comparison decides otherwise"
            );
        }
        let mut keys = match std::mem::replace(&mut change.decision, Decision::Swap(vec![])) {
            Decision::Restart(reason) => return Some(Ok(Reload::Restart(reason))),
            Decision::Swap(keys) => keys,
        };
        let users = (running.module_state.as_ref()).map_or(vec![], |m| m.users.clone());
        let edits = change.functions(running);
        let state = match self.state_over(program, &edits, &users, &mut keys) {
            Ok(state) => state,
            Err(reason) => return Some(Ok(Reload::Restart(reason))),
        };
        let running = self.running.as_mut()?;
        let defined = change.indices(running, &keys);
        kept.apply(running, program, change);
        if let Some(old) = &whole {
            let same = Facts::update(old, program, changed) == *running;
            assert!(same, "ICE: a kept comparison learns otherwise");
        }
        timings.push(("facts", start.elapsed()));
        if !keys.is_empty() {
            let start = std::time::Instant::now();
            let part = part::of(program, &defined);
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
            let done = self.install(&part.program, &define, false, &statics, state, timings);
            if let Err(e) = done {
                return Some(Err(e));
            }
            self.swaps += 1;
        }
        let compiled: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
        self.move_positions(program, Some(changed), &compiled);
        self.tell(keys.len());
        self.kept = Some(kept);
        Some(Ok(Reload::Swapped {
            functions: keys.len(),
        }))
    }

    fn reload_with(
        &mut self,
        program: &vir::Program,
        changed: Option<&[usize]>,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Reload, String> {
        if changed.is_none() {
            verify(program)?;
        }
        if self.running.is_none() {
            return Err("ICE: reload before load".into());
        }
        self.again.clear();
        if self.swaps >= MAX_SWAPS {
            let reason = format!("reclaiming the memory of {MAX_SWAPS} hot swaps");
            return Ok(Reload::Restart(reason));
        }
        if let Some(changed) = changed {
            if let Some(done) = self.reload_kept(program, changed, timings) {
                return done;
            }
        }
        self.kept = None;
        let Some(running) = &self.running else {
            return Err("ICE: reload before load".into());
        };
        let start = std::time::Instant::now();
        let facts = match changed {
            Some(changed) => Facts::update(running, program, changed),
            None => Facts::of(program),
        };
        timings.push(("facts", start.elapsed()));
        let share = classify::shares_module_state(running, &facts);
        let edits = classify::changed_functions(running, &facts);
        match classify::classify(running, &facts) {
            Decision::Restart(reason) => Ok(Reload::Restart(reason)),
            Decision::Swap(mut keys) => {
                let users = (facts.module_state.as_ref()).map_or(vec![], |m| m.users.clone());
                let state = match share {
                    false => State::New,
                    true => match self.state_over(program, &edits, &users, &mut keys) {
                        Ok(state) => state,
                        Err(reason) => return Ok(Reload::Restart(reason)),
                    },
                };
                // Nothing compiled (e.g. only comments changed): no new module either.
                if !keys.is_empty() {
                    let define: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
                    let start = std::time::Instant::now();
                    let defined: Vec<usize> = (program.funcs.iter().enumerate())
                        .filter(|(_, f)| define.contains(f.symbol.as_str()))
                        .map(|(i, _)| i)
                        .collect();
                    let part = part::of(program, &defined);
                    let own = |i: usize| part.statics.get(&i).copied();
                    let statics = Statics::of(&facts, own);
                    timings.push(("part", start.elapsed()));
                    self.install(&part.program, &define, false, &statics, state, timings)?;
                    self.swaps += 1;
                }
                let compiled: FxHashSet<&str> = keys.iter().map(String::as_str).collect();
                self.move_positions(program, changed, &compiled);
                self.running = Some(facts);
                self.tell(keys.len());
                Ok(Reload::Swapped {
                    functions: keys.len(),
                })
            }
        }
    }

    /// Compile the functions of `program` (the whole one, or the part of it they name:
    /// [`part::of`]) in `define` as a new version and switch to them; `state`: its
    /// module state. Returns the code address of each defined function.
    fn install(
        &mut self,
        program: &vir::Program,
        define: &FxHashSet<&str>,
        first: bool,
        statics: &Statics,
        state: State,
        timings: &mut Vec<(&'static str, Duration)>,
    ) -> Result<Vec<Option<usize>>, String> {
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
        let named: Vec<(&str, Vec<usize>)> = (program.funcs.iter())
            .filter(|f| define.contains(f.symbol.as_str()))
            .map(|f| (f.symbol.as_str(), positions::named(program, f)))
            .collect();
        let wanted: Vec<usize> = own_desc
            .into_iter()
            .chain(own_tables.iter().map(|t| t.1))
            .chain(named.iter().flat_map(|(_, ids)| ids.iter().copied()))
            .collect();
        let inputs = version::Inputs {
            names: &names,
            imports: &imports,
            runtime: &self.runtime,
            first,
            debug_info: self.debug_info,
            shared_statics: &shared,
            wanted_statics: &wanted,
        };
        let version = version::compile(program, &inputs, timings)?;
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
        for (i, func) in program.funcs.iter().enumerate() {
            let Some(code) = version.code[i] else {
                continue;
            };
            if roles::is_pinned(&func.symbol) {
                self.pinned.insert(func.symbol.clone(), code);
            }
        }
        let mut new_slots = new_slots.into_iter();
        for (func, trampoline) in program.funcs.iter().zip(&version.trampolines) {
            if let Some(trampoline) = trampoline {
                let slot = new_slots.next().ok_or("ICE: a trampoline without a slot")?;
                self.slots.insert(func.symbol.clone(), (slot, *trampoline));
            }
        }
        // The program finds what to run again before it reaches the new descriptor.
        match (state, before, self.module_desc) {
            (State::Over(again), Some(before), Some(desc)) => {
                self.run_again(&again, before, desc)?;
            }
            (State::New, ..) => self.record = None,
            _ => {}
        }
        // Slots last: from here on, calls reach the new code.
        let desc_funcs = own_desc.map_or_else(Vec::new, |d| descriptor_functions(program, d));
        for i in store_order(&version.trampolines, &desc_funcs) {
            let func = &program.funcs[i];
            if let (Some(code), Some((slot, _))) = (version.code[i], self.slots.get(&func.symbol)) {
                slot.set(code as *const u8);
            }
        }
        let code = version.code.clone();
        self.versions.push(version.module);
        Ok(code)
    }

    /// The version with the descriptor at `desc` takes over the block of the one at `before` and
    /// runs the initializers of `again` over it.
    fn run_again(&mut self, again: &[u32], before: usize, desc: usize) -> Result<(), String> {
        let mut runs = vec![];
        for &slot in again {
            let key = format!("{}{slot}", velt_vir::SLOT_INIT);
            let (_, code) = self
                .slots
                .get(&key)
                .ok_or("ICE: a slot without initializer")?;
            runs.push((slot, *code));
        }
        let word = (self
            .static_atomics
            .get(&velt_vir::tls::stable_id(velt_vir::REFRESH)))
        .ok_or("ICE: a descriptor without the word of the initializers to run")?;
        let last = self.record.as_ref();
        let from = last.map_or(before, refresh::Record::from);
        let record = refresh::Record::new(last, desc, from, &runs);
        word.store(
            record.address() as u64,
            std::sync::atomic::Ordering::Release,
        );
        self.record = Some(record);
        Ok(())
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
                if roles::is_pinned(key) {
                    return DevFunction {
                        reference: key.clone(),
                        trampoline: None,
                        code: defined.then(|| key.clone()),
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

    /// The session's key slot of each `ThreadLocal` the program uses, made on first sight.
    fn tls_key_slots(&mut self, program: &vir::Program) -> Vec<(String, usize)> {
        let mut out = vec![];
        for e in &program.externs {
            let Some(call) = velt_vir::tls::TlsCall::of_symbol(&e.symbol) else {
                continue;
            };
            let slot = *self.tls_keys.entry(call.id()).or_insert_with(|| leaked(0));
            let address = slot as *const std::sync::atomic::AtomicU64 as usize;
            let name = velt_vir::tls::key_symbol(call.id());
            if !out.iter().any(|(n, _)| *n == name) {
                out.push((name, address));
            }
        }
        out
    }

    /// The session's word of each static atomic the program uses, made on first sight. A named
    /// one the host's symbol table defines (std's process statics, `velt_process_*`: the host's
    /// words, which std's hook libraries import too) is the host's word, set to the program's
    /// starting value on first sight.
    fn static_atomic_words(&mut self, program: &vir::Program) -> Vec<(String, usize)> {
        let mut out = vec![];
        for s in &program.statics {
            let Some(id) = s.mutable else {
                continue;
            };
            let runtime = &self.runtime;
            let word = *self.static_atomics.entry(id).or_insert_with(|| {
                let mut start = [0u8; 8];
                let n = s.bytes.len().min(8);
                start[..n].copy_from_slice(&s.bytes[..n]);
                let start = u64::from_le_bytes(start);
                let host = (s.symbol.as_deref())
                    .and_then(|sym| runtime.iter().find(|(n, _)| n == sym))
                    .map(|(_, address)| *address);
                match host {
                    Some(address) => hosted(address, start),
                    None => leaked(start),
                }
            });
            let address = word as *const std::sync::atomic::AtomicU64 as usize;
            out.push((velt_vir::atomic::static_symbol(id), address));
        }
        out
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
            let address = if roles::is_pinned(&func.symbol) {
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

fn verify(program: &vir::Program) -> Result<(), String> {
    velt_vir::verify(program).map_err(|errs| format!("invalid VIR:\n  {}", errs.join("\n  ")))
}
