//! Interface summaries (docs/internals/design/dev-warm-front-end.md step 3, "B. Interface
//! summaries"): what other code observes of each function of a checked program, as a hash per
//! function, and the program-wide facts a body can change, as a hash per kind of fact. Two
//! versions of a program whose summaries differ only in the functions a save edited (and their
//! closures) have the same interfaces: nothing that depends on those functions needs to be
//! checked or lowered again (early cutoff).
//!
//! A function's interface is its signature as sema finished it: type parameters, parameter types
//! and pass modes (ownership), which parameters it modifies (write effects), the result type
//! (inferred or written), the error set, async and generator, `this`, its captures' modes, and
//! what the program-wide tables say of it (a fresh closure, a lock-free callback, a CPU target,
//! its value's `name` and `length`). Program-wide facts are every other field of the program
//! (`tables.rs`): the declarations other than functions (with the flags sema infers on them from
//! every body, such as a field being assigned somewhere), the implementations and conversions,
//! the type tables, the counted object types, the module state, the entry, the std definitions
//! the program reaches, the generated instances, what the dynamic tables hold, the decorators and
//! C exports, and the program's flags. The HIR structs are destructured without `..`, so a new
//! field fails to build until it is hashed here or skipped with a reason.
//!
//! Everything is hashed by structure and by name, never by `TyId`, `DefId` or `Span`: those
//! differ between two checks of programs that differ in one body (types are interned and
//! definitions added in checking order, and an edit moves the code after it). A closure is named
//! after the function it is in and its number there (`f::{closure#0}`), so its name survives an
//! edit of another function. Not covered, by design: initializer expressions of fields and
//! globals (declarations: change detection classifies their edits as other changes), and facts
//! sema keeps to itself without putting them in the HIR (which functions return fresh values,
//! `fresh_returns`), which the per-function passes read from the kept checking context.

mod disk_names;
mod fact;
mod hashing;
mod same;
mod std_defs;
mod tables;
mod types;

pub use disk_names::{DiskName, DiskNames, Place, Root};
pub use std_defs::{std_def_texts, std_defs, std_keeps, StdDef};
pub(crate) use types::Named;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{self, Def, DefId};
use fact::{named, Defined, Differs, Fact};
use hashing::Hashing;
pub use same::plainly as plainly_same;

/// The interfaces of a checked program's functions and its program-wide facts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Per function, by its qualified name (`main`, `User.greet`, `std/fs::readFile`,
    /// `main::{closure#0}`): names are unique, but one built from display text could repeat, so
    /// each name keeps the sorted hashes of every function that has it.
    fns: FxHashMap<String, Vec<u64>>,
    /// Per kind of fact, in a fixed order.
    facts: Vec<Fact>,
    /// The names of the module state's variables, hashed, in the order they are initialized in.
    slots: Vec<u64>,
    /// Those of the functions it lists (`hir::ModuleState::fns`), but for closures, which are their functions';
    /// `None` without module state.
    listed: Option<FxHashSet<u64>>,
    defs: Defined,
    /// The std functions lazy std left unchecked (stubs): a body edit that makes the program
    /// reach one is a change of the `reached std` fact, not of the function's interface.
    unchecked: FxHashSet<String>,
}

/// The fact of what the program's code does with the objects of each type: assigns them, freezes them.
pub const MARKS: &str = "types' marks";

/// The fact of which types the program has that no code names, each by its shape.
pub const SHAPES: &str = "shapes";

/// The fact of which variables the program keeps in its module state.
pub const MODULE_STATE: &str = "module state";

/// The fact of which types implement which interfaces, and by what.
pub const IMPLEMENTATIONS: &str = "implementations";

/// The fact of what the types that wait for their type arguments (`hir::Program::type_ops`) reduce to.
pub const DEFERRED: &str = "deferred types";

/// The fact of which orders the program's literals write the keys of a type in.
pub const KEY_ORDERS: &str = "key orders";

/// The fact of which types' objects keep the keys that their type lacks, and of what objects they are made.
pub const EXTRA_KEYS: &str = "extra keys";

/// The fact of which objects the program views as another type (`hir::Program::object_views`).
pub const VIEWS: &str = "object views";

/// What is said of the functions made for the types [`SHAPES`] tells of.
pub const SHAPE_FNS: &str = "object types' functions";

/// The fact of which functions of std a program has the code of.
const REACHED_STD: &str = "reached std";

/// One difference between two summaries.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    /// A function whose interface changed, or that one version has and the other doesn't.
    Fn(String),
    /// A kind of program-wide fact (`declarations`, `reached std`, ...).
    Fact(&'static str),
    /// What such a fact says of definitions only one version has: a type the edit made, a part of std it
    /// is the first to reach.
    News(&'static str),
    /// What it says of std's definitions and of types no code declares, too: one that std code reached now
    /// assigns.
    Made(&'static str),
}

impl Change {
    /// Does it say nothing of what the program's code declares?
    pub fn is_undeclared(&self) -> bool {
        matches!(self, Change::News(_) | Change::Made(_)) || *self == Change::Fact(REACHED_STD)
    }

    /// Does it say which types no code names the program has? A definition that comes or goes has its own.
    pub fn is_of_shapes(&self) -> bool {
        *self == Change::Fact(SHAPES)
    }

    /// Is it of which types there are that wait for their arguments ([`DEFERRED`])? What one reduces to goes by
    /// the type alone, so more or fewer of them say nothing of code that has the others.
    pub fn is_of_deferred(&self) -> bool {
        matches!(self, Change::News(DEFERRED) | Change::Fact(DEFERRED))
    }

    /// Is it the interface of a closure of one of `fns` (`main`, `User.greet`, without their module)?
    pub fn is_in_closure_of(&self, fns: &[&str]) -> bool {
        let Change::Fn(name) = self else {
            return false;
        };
        let outer = outer(name);
        outer != name && fns.iter().any(|f| is_named(outer, f))
    }

    /// Is it the interface of one of `fns` or of a closure of one?
    pub fn is_in(&self, fns: &[&str]) -> bool {
        let own = |name: &str| fns.iter().any(|f| is_named(name, f));
        self.is_in_closure_of(fns) || matches!(self, Change::Fn(name) if own(name))
    }
}

const CLOSURE: &str = "::{closure#";
/// What is left of a closure that is gone: a definition that nothing refers to
/// (`body/recheck.rs`).
const TAKEN_OUT: &str = "::{taken out";

/// The name of closure `name`, definition `d`, once it is gone: one of the function it was in, and no other
/// definition's.
pub(crate) fn taken_out(name: &str, d: DefId) -> String {
    format!("{}{TAKEN_OUT}#{}}}", outer(name), d.0)
}

/// Is `name` that of what a warm check leaves of a closure the edit removed: a definition no code refers to?
pub fn is_gone_closure(name: &str) -> bool {
    left_of(name).is_some()
}

/// The function that `name` is in, if it is a closure's or what is left of one; else `name`.
fn outer(name: &str) -> &str {
    let closure = || name.find(CLOSURE).map(|at| &name[..at]);
    left_of(name).or_else(closure).unwrap_or(name)
}

/// The function whose closure `name` is left of, with its number or without ([`unnumbered`]). Its end alone says so:
/// a module's path may have any text.
fn left_of(name: &str) -> Option<&str> {
    let (function, number) = name.strip_suffix('}')?.rsplit_once(TAKEN_OUT)?;
    let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (number.is_empty() || number.strip_prefix('#').is_some_and(is_number)).then_some(function)
}

/// `name` where a type or a table of the program has it: without the number, which depends on all definitions made before it.
pub(crate) fn unnumbered(name: &str) -> &str {
    left_of(name).map_or(name, |function| &name[..function.len() + TAKEN_OUT.len()])
}

/// What tells each of the definitions `of` of `p` from others of its kind and name: what other code sees of it,
/// by structure and name.
pub(crate) fn told_apart(p: &hir::Program, of: &[usize]) -> Vec<(usize, u64)> {
    let mut h = Hashing::new(p);
    (of.iter())
        .map(|&i| {
            let hash = match &p.defs[i] {
                Def::Fn(f) => h.function(DefId(i as u32), f),
                d => h.declaration(d).map_or(0, |(_, hash)| hash),
            };
            (i, hash)
        })
        .collect()
}

/// Is `f` the name of `name` (`main`, `std/fs::readFile`) without its module? A variable's
/// initializer is edited as `const x`, and a function's second definition with it.
fn is_named(name: &str, f: &str) -> bool {
    let name = crate::collect::jsx_written::name_of_first(name);
    let f = f.strip_prefix("const ").unwrap_or(f);
    name == f || name.strip_suffix(f).is_some_and(|m| m.ends_with("::"))
}

impl std::fmt::Display for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // A copy for some calls that came or went (`crate::call_copies`).
            Change::Fn(name) if name.contains(crate::call_copies::COPY) => {
                let of = name.split('#').next().unwrap_or(name);
                write!(f, "which members of a union the calls of {of} pass")
            }
            Change::Fn(name) => write!(f, "{name}"),
            Change::Fact(what) => write!(f, "the program's {what}"),
            Change::News(what) => write!(f, "what the program's {what} say of new definitions"),
            Change::Made(what) => {
                write!(
                    f,
                    "what the program's {what} say of types it doesn't declare"
                )
            }
        }
    }
}

impl Summary {
    /// The summary of a checked program.
    pub fn of(p: &hir::Program) -> Summary {
        let mut h = Hashing::new(p);
        let mut fns: FxHashMap<String, Vec<u64>> = FxHashMap::default();
        let mut unchecked = FxHashSet::default();
        let mut defs = Defined::default();
        let made: FxHashSet<DefId> = (p.anon_shapes.values().copied())
            .chain(p.union_shapes.values().copied())
            .chain(p.union_templates.values().copied())
            .collect();
        let slots: FxHashSet<DefId> = (p.module_state.iter())
            .flat_map(|m| m.in_order().into_iter().map(|i| m.slots[i as usize]))
            .collect();
        for (i, d) in p.defs.iter().enumerate() {
            let id = DefId(i as u32);
            // A variable that is gone, which only keeps its number (`crate::kept_numbers`).
            if matches!(d, Def::Global(g) if g.is_slot && !slots.contains(&id) || left_of(&g.name).is_some())
            {
                continue;
            }
            let Def::Fn(f) = d else {
                let name = h.name(id);
                if !p.unchecked.contains(&id) {
                    defs.all.insert(named(name));
                }
                let own = !name.starts_with("std/") && !made.contains(&id);
                if own && !matches!(d, Def::ExternFn(_) | Def::Absent) {
                    defs.declared.insert(named(name));
                }
                continue;
            };
            // What is left of a closure nothing refers to, and how many a check leaves says nothing.
            if left_of(&f.name).is_some() {
                continue;
            }
            if p.unchecked.contains(&id) {
                unchecked.insert(f.name.clone());
            } else {
                let hash = h.function(id, f);
                defs.all.insert(named(h.name(id)));
                if !f.name.starts_with("std/") {
                    defs.declared.insert(named(h.name(id)));
                }
                fns.entry(f.name.clone()).or_default().push(hash);
            }
        }
        fns.values_mut().for_each(|hashes| hashes.sort_unstable());
        let facts = tables::facts(&mut h);
        let slots = (p.module_state.iter())
            .flat_map(|m| m.in_order().into_iter().map(|i| &m.slots[i as usize]));
        Summary {
            fns,
            facts,
            slots: slots.map(|d| named(h.name(*d))).collect(),
            listed: p.module_state.as_ref().map(|m| {
                (m.fns.iter().map(|d| h.name(*d)))
                    .filter(|name| outer(name) == *name)
                    .map(named)
                    .collect()
            }),
            unchecked,
            defs,
        }
    }

    /// How `newer` differs from `self`: facts in their fixed order, then functions by name. A
    /// std function one version checked and the other left unchecked, or one only one version
    /// has (its module loaded on demand), is part of the `reached std` fact.
    pub fn changes(&self, newer: &Summary) -> Vec<Change> {
        if std::ptr::eq(self, newer) {
            return vec![];
        }
        let moved = self.slots_moved(newer) || self.lists_others(newer);
        let mut out: Vec<Change> = (self.facts.iter().zip(&newer.facts))
            .filter_map(|(a, b)| {
                if moved && a.what == MODULE_STATE {
                    return Some(Change::Fact(MODULE_STATE));
                }
                match a.differs(b, (&self.defs, &newer.defs)) {
                    Differs::No => None,
                    Differs::News => Some(Change::News(a.what)),
                    Differs::Made => Some(Change::Made(a.what)),
                    Differs::Yes => Some(Change::Fact(a.what)),
                }
            })
            .collect();
        // A closure of an unchecked function has no definition in that version, nor has an unchecked method
        // the entry by which an `any` calls it.
        let reached = |name: &String| {
            let outer = outer(name);
            let unchecked = |n: &str| self.unchecked.contains(n) || newer.unchecked.contains(n);
            unchecked(outer) || method_of_entry(outer).is_some_and(|m| unchecked(&m))
        };
        let loaded = |name: &String| name.starts_with("std/");
        let only_one: Vec<&String> = (self.fns.keys().filter(|n| !newer.fns.contains_key(*n)))
            .chain(newer.fns.keys().filter(|n| !self.fns.contains_key(*n)))
            .collect();
        // Loaded in one version only: reached, even where lazy std checked all of it.
        let fact = Change::Fact(REACHED_STD);
        if only_one.iter().any(|n| loaded(n)) && !out.contains(&fact) {
            let at = self.facts.iter().position(|f| f.what == REACHED_STD);
            let before = |c: &Change| match c {
                Change::Fact(f) | Change::News(f) | Change::Made(f) => {
                    self.facts.iter().position(|x| x.what == *f) < at
                }
                Change::Fn(_) => false,
            };
            let i = out.iter().take_while(|c| before(c)).count();
            out.insert(i, fact);
        }
        // One made for an object type that no code declares, as a view of its objects has: only code that is new
        // makes such a type, or none does any more.
        let (of_shapes, only_one): (Vec<&String>, Vec<&String>) =
            only_one.into_iter().partition(|name| name.starts_with('{'));
        if !of_shapes.is_empty() {
            out.push(Change::News(SHAPE_FNS));
        }
        let mut fns: Vec<Change> = (self.fns.iter())
            .filter(|(name, hashes)| newer.fns.get(*name).is_some_and(|h| h != *hashes))
            .map(|(name, _)| name)
            .chain(only_one.into_iter().filter(|name| !loaded(name)))
            .filter(|name| !reached(name))
            .map(|name| Change::Fn(name.clone()))
            .collect();
        fns.sort();
        out.extend(fns);
        out
    }

    /// Does the module state list a function that both have in one of them alone?
    fn lists_others(&self, newer: &Summary) -> bool {
        let Some((a, b)) = self.listed.as_ref().zip(newer.listed.as_ref()) else {
            return false;
        };
        let both = |n: &&u64| self.defs.all.contains(n) && newer.defs.all.contains(n);
        a.symmetric_difference(b).any(|n| both(&n))
    }

    /// Are the variables of the module state that both have initialized in another order?
    fn slots_moved(&self, newer: &Summary) -> bool {
        let both = |of: &Summary, other: &Summary| -> Vec<u64> {
            let has: FxHashSet<u64> = other.slots.iter().copied().collect();
            (of.slots.iter().copied())
                .filter(|s| has.contains(s))
                .collect()
        };
        self.slots != newer.slots && both(self, newer) != both(newer, self)
    }

    /// Does the program have a function of this name, checked?
    pub fn has(&self, name: &str) -> bool {
        self.fns.contains_key(name)
    }

    /// The number of functions summarized.
    pub fn functions(&self) -> usize {
        self.fns.values().map(Vec::len).sum()
    }
}

/// The method that `name` is the entry of for calls through `any` (`Date.<any setFullYear>`, `crate::any_defaults`).
fn method_of_entry(name: &str) -> Option<String> {
    let (class, method) = name.strip_suffix('>')?.rsplit_once(".<any ")?;
    Some(format!("{class}.{method}"))
}

/// Is `name` the qualified name of a closure in the function `outer` (at any depth)?
pub fn is_closure_of(name: &str, outer: &str) -> bool {
    name.strip_prefix(outer)
        .is_some_and(|rest| rest.starts_with("::{closure#"))
}
