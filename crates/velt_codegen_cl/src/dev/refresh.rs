//! A version whose module-level initializers changed, but not what they initialize (the slots, their
//! names and types), takes over the running block: which initializers run again, and how the program
//! hears of it (docs/internals/design/hot-reload.md "Module state").
//!
//! An initializer runs again when it changed, or when it read a slot that is made again, itself or
//! in what it called ([`Readers::again`]): its value was made of the old one. A constant without a
//! slot is in the code that uses it, so an initializer also runs again when it ran a function that
//! changed though its own text did not ([`super::DevSession::edited_are`]). A closure it only made,
//! which will read the slot when it is called, is no reader: a component stays the one it is when a
//! style it uses changes. Which function an indirect call reaches isn't known, so with one in what
//! an initializer runs, every function of that signature counts as called that any initializer names,
//! itself or in what it runs, but for one that gives a result of another size (`results`).
//!
//! The program runs them at its first access of module state through the new version's descriptor,
//! under the module lock (std/lang/hooks/module_blocks.velt `takeOver`), from the [`Record`] made
//! here. One that throws leaves its slot as it is, and the next version runs it again.

use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{Callee, Const, Function, Operand, Program, StaticId, Terminator, Ty};

use super::facts::StateHooks;
use super::part::for_each_id;
use super::{DevSession, State};

/// How much the process may grow while initializers run again, whose old values are kept (std's
/// module_blocks.velt `takeOver`): beyond it the program restarts, which gives them back.
const REPLACED_LIMIT: usize = 512 << 20;

impl DevSession {
    /// The names of the module-level values the last reload made again, for the user.
    pub fn made_again(&self) -> &[String] {
        &self.again
    }

    /// The process's memory now, in bytes: said before a reload, so that the values module-level
    /// initializers replace, which are never freed, are bounded ([`REPLACED_LIMIT`]).
    pub fn memory_is(&mut self, bytes: usize) {
        self.memory = Some(bytes);
    }

    /// The functions whose own text the next version changes (`greet`, `ui/user::User.greet`), said
    /// before its reload. An initializer that ran one keeps its value; one that ran a function changed in
    /// any other way, by a constant it uses, runs again.
    pub fn edited_are(&mut self, functions: Vec<String>) {
        self.edited = functions;
    }

    /// What the version `program`, which compiles `keys`, has the running one's block and other
    /// initializers of the slots `changed`, does with it: `Err` says why it must restart. `keys` get what the block is reached through when
    /// an initializer runs again.
    pub(super) fn state_over(
        &mut self,
        program: &Program,
        changed: &[String],
        users: &[String],
        keys: &mut Vec<String>,
    ) -> Result<State, String> {
        let edited = std::mem::take(&mut self.edited);
        let used = |k: &&String| slot_of(k).is_none() && !is_of(k, &edited);
        let ran: FxHashSet<&str> = changed.iter().filter(used).map(|k| &**k).collect();
        let changed: Vec<u32> = changed.iter().filter_map(|k| slot_of(k)).collect();
        let waiting = !changed.is_empty();
        let open = self.record.as_ref().map_or(vec![], |r| r.open(waiting));
        if changed.is_empty() && open.is_empty() && ran.is_empty() {
            return Ok(State::Kept);
        }
        let from = [changed, open].concat();
        let again = Readers::new(program).again(&from, &ran);
        if again.is_empty() {
            return Ok(State::Kept);
        }
        let names = names(program, &again);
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

    /// The version with the descriptor at `desc` takes over the block of the one at `before` and
    /// runs the initializers of `again` over it.
    pub(super) fn run_again(
        &mut self,
        again: &[u32],
        before: usize,
        desc: usize,
    ) -> Result<(), String> {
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
        let from = last.map_or(before, Record::from);
        let record = Record::new(last, desc, from, &runs);
        word.store(
            record.address() as u64,
            std::sync::atomic::Ordering::Release,
        );
        self.record = Some(record);
        Ok(())
    }
}

/// Is the function with this key one of `functions` (`greet`, `ui/user::User.greet`), or in one?
pub(crate) fn is_of(key: &str, functions: &[String]) -> bool {
    let name = super::roles::display(key);
    let name = name.split("::{closure#").next().unwrap_or(&name);
    let name = name.split('<').next().unwrap_or(name);
    functions.iter().any(|f| f == name)
}

/// The slot whose initializer the function with this key is.
pub(crate) fn slot_of(key: &str) -> Option<u32> {
    key.strip_prefix(velt_vir::SLOT_INIT)?.parse().ok()
}

/// What the program reads of a record, in words: the record before it, the descriptor, the one
/// whose block it takes over, whether the initializers run now, whether the one that ran threw, how
/// many there are, and for each its slot, its function and what became of it (module_blocks.velt
/// `R_PREV` …).
const HEAD: usize = 6;
const RUN: usize = 3;
const NOT_RUN: u64 = 0;
const THREW: u64 = 2;

/// The initializers one version runs again. Never freed: the program reads it at any time.
pub(crate) struct Record {
    words: &'static [AtomicU64],
}

impl Record {
    /// The record of the version with the descriptor at `desc`, which takes over the block of the
    /// one at `from` and runs `runs` (slot, its initializer's address), after `prev`.
    pub fn new(prev: Option<&Record>, desc: usize, from: usize, runs: &[(u32, usize)]) -> Record {
        let prev = prev.map_or(0, Record::address);
        let mut words = vec![
            prev as u64,
            desc as u64,
            from as u64,
            0,
            0,
            runs.len() as u64,
        ];
        for &(slot, code) in runs {
            words.extend([u64::from(slot), code as u64, NOT_RUN]);
        }
        let words: Vec<AtomicU64> = words.into_iter().map(AtomicU64::new).collect();
        Record {
            words: Box::leak(words.into_boxed_slice()),
        }
    }

    pub fn address(&self) -> usize {
        self.words.as_ptr() as usize
    }

    fn runs(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        (self.words[HEAD..].as_chunks::<RUN>().0.iter()).map(|[slot, _, state]| {
            let slot = slot.load(Ordering::Relaxed) as u32;
            (slot, state.load(Ordering::Acquire))
        })
    }

    /// Has the program taken the block over? (Its first initializer runs before any other does.)
    pub fn reached(&self) -> bool {
        self.words[3].load(Ordering::Acquire) != 0 || self.runs().any(|(_, s)| s != NOT_RUN)
    }

    /// The slots whose initializers threw, and with `waiting` those that have not run yet.
    pub fn open(&self, waiting: bool) -> Vec<u32> {
        (self.runs())
            .filter(|&(_, s)| s == THREW || waiting && s == NOT_RUN)
            .map(|(slot, _)| slot)
            .collect()
    }

    /// The descriptor whose block the next version takes over: this one, or the one before while
    /// the program has not reached this one.
    pub fn from(&self) -> usize {
        let at = if self.reached() { 1 } else { 2 };
        self.words[at].load(Ordering::Relaxed) as usize
    }
}

/// The names of `slots`. One that holds no value but stands for a module's top-level statements,
/// which may have done anything when they ran, is in angle brackets.
pub(crate) fn names(program: &Program, slots: &[u32]) -> Vec<String> {
    let hooks = StateHooks::new();
    let desc = (program.funcs.iter()).find_map(|f| hooks.passed(program, f));
    // The descriptor's names, NUL-terminated, in slot order.
    let names = desc
        .and_then(|d| program.statics.get(d.0 as usize))
        .and_then(|d| {
            (d.relocs.iter()).find_map(|(at, t)| match t {
                Const::Static(s) if *at == 32 => program.statics.get(s.0 as usize),
                _ => None,
            })
        });
    let names: Vec<&[u8]> = names.map_or(vec![], |n| n.bytes.split(|&b| b == 0).collect());
    let name = |&s: &u32| {
        names
            .get(s as usize)
            .map(|n| String::from_utf8_lossy(n).into_owned())
    };
    slots.iter().filter_map(name).collect()
}

/// The functions of std/lang/hooks/error.velt, which writes the report of an uncaught error.
const REPORT: &str = "_V3stdP4langP5hooksP5errorN";

/// What one function does itself, as far as the slots its caller reads are concerned.
#[derive(Default)]
struct Does {
    calls: Vec<usize>,
    /// Functions it takes the address of: a closure it makes, a table it names.
    names: Vec<usize>,
    /// Slots it reads; `None` in it: one that isn't known.
    reads: Vec<Option<u32>>,
    /// The signatures of the function values it calls, each with the size of what its arguments
    /// point at.
    indirect: Vec<(Signature, Vec<Option<u64>>)>,
}

type Signature = (Vec<Ty>, Ty);

/// Finds the initializers that read a slot.
pub(crate) struct Readers<'p> {
    program: &'p Program,
    hooks: StateHooks,
    does: FxHashMap<usize, Does>,
    /// The initializer of each slot.
    slots: FxHashMap<u32, usize>,
    /// The functions the initializers name in all they run, by signature: what an indirect call in
    /// one may reach.
    named: FxHashMap<Signature, Vec<usize>>,
}

impl<'p> Readers<'p> {
    pub fn new(program: &'p Program) -> Readers<'p> {
        let slots = program.funcs.iter().enumerate();
        let mut readers = Readers {
            program,
            hooks: StateHooks::new(),
            does: FxHashMap::default(),
            slots: slots
                .filter_map(|(i, f)| Some((slot_of(&f.symbol)?, i)))
                .collect(),
            named: FxHashMap::default(),
        };
        readers.find_named();
        readers
    }

    /// `changed`, the slots whose initializers ran one of the functions `ran`, and those whose
    /// initializers read one of these or of the ones they add, in the order they are initialized
    /// in.
    pub fn again(&mut self, changed: &[u32], ran: &FxHashSet<&str>) -> Vec<u32> {
        let mut all: Vec<u32> = self.slots.keys().copied().collect();
        all.sort_unstable();
        let mut again: FxHashSet<u32> = changed.iter().copied().collect();
        let reads: Vec<(u32, Option<FxHashSet<u32>>)> = (all.iter())
            .filter(|s| !again.contains(s))
            .map(|&s| (s, self.reads(s, ran)))
            .collect();
        // An initializer reads only slots made before it, but for what a function it calls does
        // later: until nothing is added.
        loop {
            let more: Vec<u32> = (reads.iter())
                .filter(|(s, _)| !again.contains(s))
                .filter(|(_, r)| (r.as_ref()).is_none_or(|r| r.iter().any(|s| again.contains(s))))
                .map(|&(s, _)| s)
                .collect();
            if more.is_empty() {
                break;
            }
            again.extend(more);
        }
        all.retain(|s| again.contains(s));
        all
    }

    /// The slots the initializer of `slot` reads, in all it calls; `None`: one that isn't known, or
    /// it calls one of `ran`.
    fn reads(&mut self, slot: u32, ran: &FxHashSet<&str>) -> Option<FxHashSet<u32>> {
        let mut out = FxHashSet::default();
        for f in self.runs(vec![*self.slots.get(&slot)?]) {
            if (self.program.funcs.get(f)).is_some_and(|f| ran.contains(&*f.symbol)) {
                return None;
            }
            for r in &self.does(f).reads {
                out.insert((*r)?);
            }
        }
        Some(out)
    }

    /// The functions that run when those of `todo` do, them included. An indirect call reaches
    /// every function of its signature that any initializer names in all it runs: whatever one
    /// finds in a slot, or gets from a function it calls, was put there by an initializer.
    fn runs(&mut self, mut todo: Vec<usize>) -> FxHashSet<usize> {
        let mut seen = FxHashSet::default();
        while let Some(f) = todo.pop() {
            if !seen.insert(f) {
                continue;
            }
            let does = self.does(f);
            todo.extend(&does.calls);
            for (s, sizes) in does.indirect.clone() {
                let may_be = |f: &&usize| {
                    let written = super::results::written(self.program, **f);
                    let given = written.map(|(at, n)| (sizes.get(at).copied().flatten(), n));
                    given.is_none_or(|(given, n)| given.is_none_or(|given| given == n))
                };
                todo.extend(self.named.get(&s).into_iter().flatten().filter(may_be));
            }
        }
        seen
    }

    /// Finds [`Readers::named`]: what the initializers name in all they run, which grows with what
    /// their indirect calls reach.
    fn find_named(&mut self) {
        let inits: Vec<usize> = self.slots.values().copied().collect();
        let mut found = 0;
        loop {
            let mut named: FxHashSet<usize> = FxHashSet::default();
            for f in self.runs(inits.clone()) {
                named.extend(&self.does(f).names);
            }
            if named.len() == found {
                return;
            }
            found = named.len();
            self.named.clear();
            for f in named {
                if let Some(func) = self.program.funcs.get(f) {
                    let of = (func.params.clone(), func.ret);
                    self.named.entry(of).or_default().push(f);
                }
            }
        }
    }

    fn does(&mut self, f: usize) -> &Does {
        if !self.does.contains_key(&f) {
            let does = (self.program.funcs.get(f)).map_or_else(Does::default, |f| self.look(f));
            self.does.insert(f, does);
        }
        &self.does[&f]
    }

    fn look(&self, func: &Function) -> Does {
        let mut out = Does::default();
        // The state's own functions: their callers name the slot.
        if func.symbol.starts_with("_Gmodule_") && slot_of(&func.symbol).is_none() {
            return out;
        }
        // Nor is a value made of what the report of an uncaught error runs (an error's `toString`):
        // the initializer threw.
        if func.symbol.starts_with(REPORT) {
            return out;
        }
        // Dropping a value runs no initializer's code.
        let pointed = super::results::Pointed::of(self.program, func);
        let drops = func.symbol.starts_with("_Gdrop") || func.symbol.starts_with("_Gdyndrop");
        for b in &func.blocks {
            let Terminator::Call { callee, args, .. } = &b.term else {
                continue;
            };
            let slot = |at: usize| match args.get(at) {
                Some(Operand::Const(Const::Int(n), _)) => u32::try_from(*n).ok(),
                _ => None,
            };
            match callee {
                Callee::Func(f) => {
                    let symbol = (self.program.funcs.get(f.0 as usize)).map(|f| f.symbol.as_str());
                    match symbol {
                        Some("_Gmodule_state" | "_Gmodule_state_process") => {
                            out.reads.push(slot(0));
                        }
                        Some(s) if self.hooks.is_state(s) => out.reads.push(slot(1)),
                        _ => out.calls.push(f.0 as usize),
                    }
                }
                Callee::Extern(e) => {
                    let e = self.program.externs.get(e.0 as usize);
                    if e.is_some_and(|e| e.symbol == "velt_module_state") {
                        out.reads.push(slot(1));
                    }
                }
                Callee::Ptr { params, ret, .. } if !drops => {
                    let sizes = pointed.sizes(args);
                    let call = ((params.clone(), *ret), sizes);
                    if !out.indirect.contains(&call) {
                        out.indirect.push(call);
                    }
                }
                Callee::Ptr { .. } => {}
            }
        }
        let mut statics = vec![];
        for_each_id(&mut func.clone(), &mut |c| match c {
            Const::Func(f) => out.names.push(f.0 as usize),
            Const::Static(s) => statics.push(*s),
            _ => {}
        });
        let mut seen = FxHashSet::default();
        while let Some(StaticId(s)) = statics.pop() {
            if !seen.insert(s) {
                continue;
            }
            for (_, target) in self
                .program
                .statics
                .get(s as usize)
                .map_or(&[][..], |s| &s.relocs)
            {
                match target {
                    Const::Func(f) => out.names.push(f.0 as usize),
                    Const::Static(s) => statics.push(*s),
                    _ => {}
                }
            }
        }
        out.names.sort_unstable();
        out.names.dedup();
        out.names.retain(|f| !out.calls.contains(f));
        out
    }
}
