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
//! an initializer runs, every function of that signature it could have handed on or found in a slot
//! counts as called.
//!
//! The program runs them at its first access of module state through the new version's descriptor,
//! under the module lock (std/lang/hooks/module_blocks.velt `takeOver`), from the [`Record`] made
//! here. One that throws leaves its slot as it is, and the next version runs it again.

use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{Callee, Const, Function, Operand, Program, StaticId, Terminator, Ty};

use super::facts::StateHooks;
use super::part::for_each_id;

/// Is the function with this key one of `functions` (`greet`, `User.greet`), or in one?
pub(crate) fn is_of(key: &str, functions: &[String]) -> bool {
    let name = super::roles::display(key);
    let name = name.split("::{closure#").next().unwrap_or(&name);
    let name = name.split('<').next().unwrap_or(name);
    (functions.iter()).any(|f| {
        (name.strip_suffix(f.as_str())).is_some_and(|rest| rest.is_empty() || rest.ends_with("::"))
    })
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

/// What one function does itself, as far as the slots its caller reads are concerned.
#[derive(Default)]
struct Does {
    calls: Vec<usize>,
    /// Functions it takes the address of: a closure it makes, a table it names.
    names: Vec<usize>,
    /// Slots it reads; `None` in it: one that isn't known.
    reads: Vec<Option<u32>>,
    /// The signatures of the function values it calls.
    indirect: Vec<Signature>,
}

type Signature = (Vec<Ty>, Ty);

/// Finds the initializers that read a slot.
pub(crate) struct Readers<'p> {
    program: &'p Program,
    hooks: StateHooks,
    does: FxHashMap<usize, Does>,
    /// The initializer of each slot.
    slots: FxHashMap<u32, usize>,
}

impl<'p> Readers<'p> {
    pub fn new(program: &'p Program) -> Readers<'p> {
        let slots = program.funcs.iter().enumerate();
        Readers {
            program,
            hooks: StateHooks::new(),
            does: FxHashMap::default(),
            slots: slots
                .filter_map(|(i, f)| Some((slot_of(&f.symbol)?, i)))
                .collect(),
        }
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
        let mut seen = FxHashSet::default();
        let mut names: Vec<usize> = vec![];
        let mut indirect: Vec<Signature> = vec![];
        let mut todo = vec![*self.slots.get(&slot)?];
        loop {
            while let Some(f) = todo.pop() {
                if !seen.insert(f) {
                    continue;
                }
                if (self.program.funcs.get(f)).is_some_and(|f| ran.contains(&*f.symbol)) {
                    return None;
                }
                let does = self.does(f);
                for s in &does.indirect {
                    if !indirect.contains(s) {
                        indirect.push(s.clone());
                    }
                }
                todo.extend(&does.calls);
                names.extend(&does.names);
                for r in does.reads.clone() {
                    let r = r?;
                    // A function kept in that slot, for an indirect call.
                    if out.insert(r) {
                        if let Some(&init) = self.slots.get(&r) {
                            names.extend(self.does(init).names.clone());
                        }
                    }
                }
            }
            let program = self.program;
            let called = |f: &usize| {
                (program.funcs.get(*f))
                    .is_some_and(|f| indirect.iter().any(|(p, r)| f.params == *p && f.ret == *r))
            };
            todo.extend(names.iter().filter(|f| !seen.contains(f) && called(f)));
            if todo.is_empty() {
                return Some(out);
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
        // Dropping a value runs no initializer's code.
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
                    out.indirect.push((params.clone(), *ret));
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
