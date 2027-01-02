//! Codegen units: splitting a large program into modules that clang compiles in parallel.
//!
//! clang's time is linear in the size of the IR, so a release build of a large program is one
//! long single-threaded clang run. Large programs (or any, with `VELT_CODEGEN_UNITS`) are split
//! into units, one module and one object each. By default (`plan_groups`) a unit's contents
//! depend on its own functions only: call chains are grouped up to a fixed weight
//! (`place::groups_of`), and each group goes to the unit that a hash of its first function's
//! symbol picks, one unit per `GROUP_UNIT_WEIGHT`, so a release build after an edit recompiles
//! the units of the changed functions and of those importing their bodies, and takes the rest
//! from the build cache. The changed functions are those whose code changed after inlining: in a
//! program past the inliner's knee (`velt_opt::inline`), as nearly every split one is, library
//! functions too, so an edit of examples/http_hello's entry file recompiles between a quarter and
//! most of its units. A small program with tasks has the executor in units of their own, and all
//! else in one (`plan_executor`). The contiguous split below (`plan_apart`, `VELT_CODEGEN_GROUPS=0`, or
//! `plan` with `VELT_CODEGEN_UNITS`) cuts units of similar size:
//! - placement (`place`) keeps call chains together: mutually recursive functions and small
//!   callees go to the unit of their first caller, larger callees next to it, and units are
//!   contiguous runs of such groups;
//! - the root module's functions (the entry file's: `own_code`) get a unit of their own, the
//!   last, and the library units are placed from the library's functions alone and import no
//!   body of the root module: an edit of the entry file recompiles that unit only, and the
//!   library units' modules come from the build cache (a static's name comes from its contents,
//!   not its index, so the program's new strings rename nothing in them). An edit that makes more
//!   library code live (the first call of a std function) recompiles the units that code lands
//!   in;
//! - an internal function referenced from another unit (call, address, vtable slot) becomes a
//!   `hidden` external symbol of its unit (its name is already unique in the program), and the
//!   other units declare it `hidden` too, so their calls and address computations are direct and
//!   PC-relative (no PLT or GOT); an exported function (`velt_main`) keeps default visibility,
//!   since the entry object calls it by name, and is declared `dso_local`;
//! - bytes whose address means nothing (a string, a table of numbers) are defined `private` by
//!   every unit that uses them (`copied_per_unit`); any other static is defined by the first unit that
//!   uses it (`hidden` when others use it too: the runtime compares some static addresses, e.g.
//!   type descriptors, so there must be one copy), and the other units get an
//!   `available_externally` copy, so its contents stay visible to their optimizer
//!   (devirtualization through vtables);
//! - small functions of other units that a unit's (not huge) functions call are imported as
//!   `available_externally` copies (like ThinLTO's function import): LLVM can inline them, and
//!   emits no code for them; a function marked `@inline` is imported into every unit that calls
//!   it, whatever the caller's size, as are the `@inline` callees of the bodies imported.
//!
//! The rest of cross-unit optimization is lost (inlining of larger callees and interprocedural
//! analyses of the functions made external). With placement keeping hot call chains together,
//! large programs run as fast as unsplit ones; small programs are one unit but for the executor
//! (`unit_count`).
//!
//! Modules: `graph` (references, the reference graph and its components), `place` (which unit
//! defines each function).

mod graph;
mod place;
pub(crate) mod ready;

use std::collections::BTreeSet;

use velt_vir::vir;

pub(crate) use graph::{components, Refs};

/// Functions of at most this weight are imported into the units that call them...
const IMPORT_WEIGHT: usize = 40;
/// ...from callers of at most this weight. Inlining thousands of callees into one huge function
/// (a generated `main`) made its unit slower than the whole program in one unit (long_main_4000:
/// 218 s against 138 s; without imports 106 s), and buys little at run time.
const IMPORT_CALLER_WEIGHT: usize = 5_000;
/// One copy per unit can serve many calls in the same function. A short arithmetic
/// helper can pass the usual limit just from argument checks that LLVM folds away.
/// Keep this to numeric leaves: extending it to the code that copies objects grew
/// the sigx page by 1.1% (manyPush alone was inlined at over 500 more sites).
const REPEATED_IMPORT_WEIGHT: usize = 64;
const REPEATED_SITES: usize = 4;
/// Callees of at most this weight are imported whatever the caller's weight: glue such as
/// `_Ganynumber_f64` (one load) and `_Gdyndrop_f64` (a decrement and a free), which a large
/// `main` calls around every `any` value it boxes. Left as calls once the program is split by
/// content (`main` in a unit of its own), they kept LLVM from removing the boxes:
/// bench/proxy/member_call_route ran 2.5 times the instructions.
const TINY_IMPORT_WEIGHT: usize = 16;
/// A helper that placement split off from its first referrer's group because several groups call
/// it (`place::groups_of`) is imported into that referrer's unit up to this weight: there, as
/// before the split, LLVM can inline it, and a weight before optimization says little about what
/// is left after it (std's `between`, 190 statements, folds to a few instructions with its
/// callers' constant arguments: to_fixed +26.8% without it). Every callee up to 400 into every
/// calling unit cost 20.8% more instructions in todo-api's cold build, and imports into every
/// unit that calls a split helper changed 13 of 49 units when a new `Error` subclass split more
/// (#2943).
const SPLIT_IMPORT_WEIGHT: usize = 400;

/// How one unit's module is made.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Unit {
    /// Functions defined by this unit (indices into `program.funcs`, ascending).
    pub defines: Vec<usize>,
    /// Functions of other units copied in as `available_externally` (ascending).
    pub imports: Vec<usize>,
    /// Functions of other units referenced but not imported (declared; ascending).
    pub declares: Vec<usize>,
    /// Statics the unit defines: the ones its functions use, directly or through other statics,
    /// that no earlier unit uses (ascending).
    pub statics: Vec<usize>,
    /// Statics an earlier unit defines that this one uses (`available_externally`; ascending).
    pub static_imports: Vec<usize>,
    /// The unit is an object of std code the std cache serves to release builds
    /// ([`crate::emit_served_object`]), whose personality the program defines.
    pub served: bool,
    /// The unit is linked with ready objects, or one of them (`ready`): of the texts and tables that
    /// several have, the linker keeps one.
    pub ready: bool,
}

/// Which definitions other units refer to: they get `hidden` instead of local linkage.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Shared {
    /// Per function: referenced from a unit that does not define it.
    pub funcs: Vec<bool>,
    /// Per static: used by a unit that does not define it.
    pub statics: Vec<bool>,
    /// Per function: it runs once or rarely, and is compiled for size (`ready`; empty: none).
    pub small: Vec<bool>,
}

/// A split of the program into units.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub units: Vec<Unit>,
    pub shared: Shared,
}

/// A program below this many statements (VIR, after `velt_opt`) is one unit, but for the executor's
/// ([`EXECUTOR_APART`]). Small programs lose the most to a split: LLVM
/// inlines otherwise wherever a cut goes through a hot chain, with the bodies at hand or not. In four
/// contiguous units bench/object_assign_order took 20 % more time, and bench/stdport/url_parse_wide
/// and brotli_decode 13 % and 8 % more instructions.
const ONE_UNIT_BELOW: usize = 80_000;
/// A program below [`ONE_UNIT_BELOW`] with at least this many statements of the executor gets units
/// for that and one for all else ([`plan_executor`]). Every program with a task carries about 35 000
/// (more on Windows), half of what a small one has: together they took one clang 5 s. The program's
/// chains stay whole, and what it calls of the executor's small functions is copied in, so
/// bench/async runs as in one unit.
const EXECUTOR_APART: usize = 16_000;
/// How many units [`plan_executor`] makes of the executor, by its call chains: about as much for one
/// clang as the rest of a small program.
const EXECUTOR_UNITS: usize = 2;
/// At most this many units when the count is chosen from the size, up to `MAX_UNIT_WEIGHT`
/// statements per unit. Programs split into 4 run as fast as in one unit (within ±3 %,
/// bench/RESULTS.md); in 8, binary-trees and fib ran 5 % slower (the same machine code, placed
/// differently).
const MAX_UNITS: usize = 4;
/// Larger programs get units of at most this many statements (about 600,000 IR lines; clang takes
/// minutes on one), so that one clang process does not take the whole build: sigx's small-page,
/// 22 million IR lines in 4 units, spent 907 of its 1,091 seconds of code generation in one.
/// Every benchmark program is far below.
const MAX_UNIT_WEIGHT: usize = 200_000;
/// ...at most this many of them.
const MAX_LARGE_UNITS: usize = 16;

/// Number of units for `program`: `requested` (at least 1, at most one per function), else one
/// below `ONE_UNIT_BELOW` statements, with the executor's beside it ([`executor_apart`]), from there `MAX_UNITS`; a program too
/// large for `MAX_UNITS` units of `MAX_UNIT_WEIGHT` gets units of that weight, at most
/// `MAX_LARGE_UNITS`. The count depends on the program only, never on the machine, so the objects
/// are the same everywhere.
pub(crate) fn unit_count(program: &vir::Program, requested: Option<usize>) -> usize {
    let count = requested.unwrap_or_else(|| match executor_apart(program) {
        true => 1 + EXECUTOR_UNITS,
        false => count_for(statements(program)),
    });
    count.min(program.funcs.len()).max(1)
}

/// Is `program` large enough for units by content ([`plan_groups`]) when no count is requested?
pub(crate) fn by_content(program: &vir::Program) -> bool {
    statements(program) >= ONE_UNIT_BELOW
}

/// Is `program` split by [`plan_executor`] when no count is requested?
pub(crate) fn executor_apart(program: &vir::Program) -> bool {
    let executor = program.funcs.iter().filter(|f| is_executor(&f.symbol));
    !by_content(program) && executor.map(weight).sum::<usize>() >= EXECUTOR_APART
}

/// The weight of the whole program.
fn statements(program: &vir::Program) -> usize {
    program.funcs.iter().map(weight).sum()
}

/// [`unit_count`] of a program of `total` statements, the executor aside.
pub(crate) fn count_for(total: usize) -> usize {
    if total < ONE_UNIT_BELOW {
        1
    } else if total <= MAX_UNITS * MAX_UNIT_WEIGHT {
        MAX_UNITS
    } else {
        total.div_ceil(MAX_UNIT_WEIGHT).min(MAX_LARGE_UNITS)
    }
}

/// Is `symbol` a function of the executor in Velt (std/lang/hooks/sched*.velt)?
fn is_executor(symbol: &str) -> bool {
    (symbol.strip_prefix("_V3stdP4langP5hooksP"))
        .map(|module| module.trim_start_matches(|c: char| c.is_ascii_digit()))
        .is_some_and(|module| module.starts_with("sched__"))
}

/// All of `program` but the executor in one unit, and the executor in [`EXECUTOR_UNITS`]. The first
/// gets the bodies it calls of the executor's functions up to [`SPLIT_IMPORT_WEIGHT`], as LLVM
/// inlined them in one unit (bench/async/root_yields is 3 % slower without them).
pub(crate) fn plan_executor(program: &vir::Program) -> Plan {
    let refs = References::of(program);
    let (owner, copied) = owners_of_executor(program, &refs);
    assemble(program, &refs, &owner, &copied, None)
}

/// The unit of every function in [`plan_executor`], and of one of the executor the first, which may get
/// its body.
fn owners_of_executor(
    program: &vir::Program,
    refs: &References,
) -> (Vec<usize>, Vec<Option<usize>>) {
    let rest: Vec<bool> = program
        .funcs
        .iter()
        .map(|f| !is_executor(&f.symbol))
        .collect();
    // `owners_apart` numbers the executor's first.
    let placed = owners_apart(program, refs, &rest, EXECUTOR_UNITS);
    let last = placed.iter().max().copied().unwrap_or(0);
    let owner: Vec<usize> = (placed.iter())
        .map(|&u| if u == last { 0 } else { u + 1 })
        .collect();
    let copied: Vec<Option<usize>> = (owner.iter()).map(|&u| (u > 0).then_some(0)).collect();
    (owner, copied)
}

/// Split `program` into (at most) `count` units of similar weight (see `place`).
pub(crate) fn plan(program: &vir::Program, count: usize) -> Plan {
    let count = count.clamp(1, program.funcs.len().max(1));
    let refs = References::of(program);
    let exported: Vec<bool> = (program.funcs.iter())
        .map(|f| f.linkage == vir::Linkage::Export)
        .collect();
    let owner = place::owners(&exported, &refs.weights, &refs.funcs, &refs.statics, count);
    assemble(program, &refs, &owner, &[], None)
}

/// [`plan`] for a count chosen from the program's size (`unit_count` without a request): the
/// root module (`own_code`) gets a unit of its own after the `count` library units, which are
/// placed as if it were not there, so an edit of the entry file changes its unit only and the
/// library units' modules, the same as before, come from the build cache. A requested count
/// (`VELT_CODEGEN_UNITS`) is [`plan`]'s: exactly that many units.
pub(crate) fn plan_apart(program: &vir::Program, count: usize) -> Plan {
    let count = count.clamp(1, program.funcs.len().max(1));
    match own_code(program) {
        Some(own) if count >= 2 => {
            let refs = References::of(program);
            let owner = owners_apart(program, &refs, &own, count);
            assemble(program, &refs, &owner, &[], None)
        }
        _ => plan(program, count),
    }
}

/// A split into units whose contents depend on the functions in them, not on the rest of the
/// program (`VELT_CODEGEN_GROUPS=<count>`): call-chain groups of at most [`GROUP_WEIGHT`]
/// (`place::groups_of`), each in the unit that a hash of its first function's symbol picks out of
/// `count`. An edit that changes one function's code changes the units of that function and of
/// the functions that import its body, and no other unit's module, so the others come from the
/// build cache.
pub(crate) fn plan_groups(program: &vir::Program, count: GroupCount) -> Plan {
    let refs = References::of(program);
    let (owner, split_unit) = owners_by_content(program, &refs, count);
    assemble(program, &refs, &owner, &split_unit, None)
}

/// The unit of every function in [`plan_groups`], and of a split helper its first referrer's
/// ([`SPLIT_IMPORT_WEIGHT`]).
fn owners_by_content(
    program: &vir::Program,
    refs: &References,
    count: GroupCount,
) -> (Vec<usize>, Vec<Option<usize>>) {
    let exported: Vec<bool> = (program.funcs.iter())
        .map(|f| f.linkage == vir::Linkage::Export)
        .collect();
    let side: Vec<u8> = (program.funcs.iter()).map(|f| side_of(&f.symbol)).collect();
    let (group, split) = place::groups_of(
        &exported,
        &refs.weights,
        &refs.funcs,
        &refs.statics,
        GROUP_WEIGHT,
        &side,
    );
    let groups = group.iter().max().map_or(0, |&g| g + 1);
    let mut first = vec![usize::MAX; groups];
    for (f, &g) in group.iter().enumerate() {
        first[g] = first[g].min(f);
    }
    // Three pools of units: std's (and glue); the program's own code and its packages', which
    // edits change, in smaller units; and module state's code, which a module `let` changes, in
    // one unit, so that a new `let` changes no unit of the others.
    let group_side = |g: usize| (program.funcs.get(first[g])).map_or(STD, |f| side_of(&f.symbol));
    let (std_units, own_units, state_units) = match count {
        GroupCount::Fixed(n) => (n.max(1), 0, 0),
        GroupCount::BySize => {
            let mut weight = [0usize; 3];
            for (f, &g) in group.iter().enumerate() {
                weight[group_side(g) as usize] += refs.weights[f];
            }
            (
                weight[STD as usize].div_ceil(GROUP_UNIT_WEIGHT).max(1),
                weight[OWN as usize].div_ceil(OWN_UNIT_WEIGHT),
                usize::from(weight[MODULE_STATE as usize] > 0),
            )
        }
    };
    let total = std_units + own_units + state_units;
    // A group of statics alone has no function, and no unit.
    let bucket: Vec<usize> = (0..groups)
        .map(|g| match program.funcs.get(first[g]) {
            None => 0,
            Some(f) => {
                let h = symbol_hash(&f.symbol);
                match group_side(g) {
                    MODULE_STATE if state_units > 0 => std_units + own_units,
                    OWN | MODULE_STATE if own_units > 0 => {
                        std_units + (h % own_units as u64) as usize
                    }
                    _ => (h % std_units as u64) as usize,
                }
            }
        })
        .collect();
    // Units numbered by bucket, without the empty ones.
    let mut used = vec![false; total];
    for &g in &group {
        used[bucket[g]] = true;
    }
    let mut number = vec![0usize; total];
    let mut next = 0;
    for b in 0..total {
        if used[b] {
            number[b] = next;
            next += 1;
        }
    }
    let owner: Vec<usize> = group.iter().map(|&g| number[bucket[g]]).collect();
    // A split helper's first referrer's unit (`SPLIT_IMPORT_WEIGHT`).
    let split_unit: Vec<Option<usize>> = (split.iter())
        .map(|s| s.map(|g| number[bucket[g]]))
        .collect();
    (owner, split_unit)
}

/// How many units [`plan_groups`] makes: a fixed count (`VELT_CODEGEN_GROUPS=<n>`, one pool), or
/// from the program's size, one unit per [`GROUP_UNIT_WEIGHT`] of std's code and one per
/// [`OWN_UNIT_WEIGHT`] of the rest, and one for module state's code ([`MODULE_STATE`]). The count
/// depends on the program only, never on the machine or the clang, so the split, and the build
/// cache's keys, are the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroupCount {
    Fixed(usize),
    BySize,
}

/// The pool of units a function goes to in [`plan_groups`] (`side_of`): std's code, or generated
/// glue (`_G…`), whose code an edit of the program rarely changes...
const STD: u8 = 0;
/// ...the program's own code or a package's...
const OWN: u8 = 1;
/// ...or module state's: its functions (`MODULE_STATE_PREFIX`), which a module `let` changes, and
/// std's hooks of module state (`MODULE_STATE_HOOKS`), more of which a program's first
/// module-level `let` makes live (the blocks' allocation, the lock's slow path). Among std's units
/// the hooks changed the units they landed in, and among the program's they moved its other
/// functions between units (#2943).
const MODULE_STATE: u8 = 2;

fn side_of(symbol: &str) -> u8 {
    let std = ["_V3std", "_V15_3cgenerated_3eP3std", "_G", "std_"];
    if symbol.starts_with(MODULE_STATE_PREFIX)
        || MODULE_STATE_HOOKS.iter().any(|p| symbol.starts_with(p))
    {
        MODULE_STATE
    } else if std.iter().any(|p| symbol.starts_with(p)) {
        STD
    } else {
        OWN
    }
}

/// Statements (VIR, after `velt_opt`) per unit of std's code in [`plan_groups`]: about 3 MB of
/// LLVM IR (todo-api: 126 bytes of IR per statement). Each unit is a clang process with a
/// start-up of its own, and each copies in the small bodies it calls, so smaller units make a
/// cold build cost more; at this size todo-api's cold build retires 1.2% more instructions in
/// clang than the contiguous split.
const GROUP_UNIT_WEIGHT: usize = 24_000;

/// ...and of the program's own code and its packages', which edits change: an edit recompiles
/// about one such unit when it changes no library function (todo-api's release body edit, with
/// inline allowances of their own for library functions: 0.23 s of codegen, against 1.04 s in
/// units of `GROUP_UNIT_WEIGHT`), and a cold build retires 1.3-1.8% more instructions in clang
/// (app10k, todo-api).
const OWN_UNIT_WEIGHT: usize = 4_000;

/// [`plan_groups`]: a group stops growing at this weight.
const GROUP_WEIGHT: usize = 2_000;

/// FNV-1a of a symbol: the same in every build.
fn symbol_hash(symbol: &str) -> u64 {
    symbol.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Per function: is it the program's own: the root module's (the program's entry file; its
/// symbol says, [`velt_vir::mangle::is_root_module`]), or a function of the program's module
/// state (`_Gmodule_…`: its initializers, its drop, its lookup, which name the state's
/// descriptor), all of which a module `let` changes? No library unit copies in an own body. Other
/// glue (`_G…`) depends on its type only, and `velt_main` (the start-up code, large, which calls
/// the state's functions and inlines none of them: velt_opt `inline`) on std, so they stay with
/// the libraries. The program's other modules are not told apart from packages (both are
/// root-relative paths), so they stay with the libraries too. `None` unless the program has
/// functions of both kinds.
fn own_code(program: &vir::Program) -> Option<Vec<bool>> {
    let own: Vec<bool> = (program.funcs.iter())
        .map(|f| is_root_module(&f.symbol) || f.symbol.starts_with(MODULE_STATE_PREFIX))
        .collect();
    (own.contains(&true) && own.contains(&false)).then_some(own)
}

pub(crate) use velt_vir::mangle::is_root_module;

/// The symbols of module state's functions (velt_vir's lower/module_state.rs), the program's own
/// ([`own_code`], [`side_of`]).
const MODULE_STATE_PREFIX: &str = "_Gmodule_";

/// The symbol prefixes of std's module-state hooks (std/lang/hooks/module_blocks.velt and
/// sched_module.velt), placed with module state's functions ([`side_of`]).
const MODULE_STATE_HOOKS: [&str; 2] = [
    "_V3stdP4langP5hooksP14module__blocksN",
    "_V3stdP4langP5hooksP13sched__moduleN",
];

/// [`place::owners`] of the library functions alone, numbered among themselves, as if the
/// program's own functions (`own`) were not there: adding, removing or growing those changes no
/// library unit. The own functions all go to one more unit, the last.
fn owners_apart(
    program: &vir::Program,
    refs: &References,
    own: &[bool],
    count: usize,
) -> Vec<usize> {
    let library: Vec<usize> = (0..own.len()).filter(|&f| !own[f]).collect();
    let mut index = vec![usize::MAX; own.len()];
    for (i, &f) in library.iter().enumerate() {
        index[f] = i;
    }
    let renumber = |r: &Refs| Refs {
        calls: r
            .calls
            .iter()
            .filter(|&(&f, _)| !own[f])
            .map(|(&f, &sites)| (index[f], sites))
            .collect(),
        addresses: (r.addresses.iter())
            .filter(|&&f| !own[f])
            .map(|&f| index[f])
            .collect(),
        statics: r.statics.clone(),
        externs: r.externs.clone(),
    };
    let exported: Vec<bool> = (library.iter())
        .map(|&f| program.funcs[f].linkage == vir::Linkage::Export)
        .collect();
    let weights: Vec<usize> = library.iter().map(|&f| refs.weights[f]).collect();
    let funcs: Vec<Refs> = library.iter().map(|&f| renumber(&refs.funcs[f])).collect();
    let statics: Vec<Refs> = refs.statics.iter().map(renumber).collect();
    let placed = place::owners(&exported, &weights, &funcs, &statics, count);
    let units = placed.iter().max().map_or(0, |&u| u + 1);
    let mut owner = vec![units; own.len()];
    for (i, &f) in library.iter().enumerate() {
        owner[f] = placed[i];
    }
    owner
}

/// The plan for a given unit of every function (`owner`; units numbered from 0, none empty).
#[cfg(test)]
pub(crate) fn plan_placed(program: &vir::Program, owner: &[usize]) -> Plan {
    assemble(program, &References::of(program), owner, &[], None)
}

/// Weights and references of a program's functions and statics.
struct References {
    weights: Vec<usize>,
    funcs: Vec<Refs>,
    statics: Vec<Refs>,
}

impl References {
    fn of(program: &vir::Program) -> References {
        let (n, n_statics) = (program.funcs.len(), program.statics.len());
        // `velt_vir::verify` guarantees valid ids; out-of-range ones are dropped all the same.
        References {
            weights: program.funcs.iter().map(weight).collect(),
            funcs: (program.funcs.iter())
                .map(|f| Refs::of_function(f).within(n, n_statics))
                .collect(),
            statics: (program.statics.iter())
                .map(|s| Refs::of_static(s).within(n, n_statics))
                .collect(),
        }
    }
}

/// Imports, declarations and statics of every unit, given the unit of every function, and per
/// function that placement split off from its first referrer's group as shared, that group's unit
/// (`split`, `place::groups_of`; empty: none). `ready`: what other objects of the link define, which no
/// unit does, and what those name.
fn assemble(
    program: &vir::Program,
    all_refs: &References,
    owner: &[usize],
    split: &[Option<usize>],
    ready: Option<&ready::Linked>,
) -> Plan {
    let (n, n_statics) = (program.funcs.len(), program.statics.len());
    let (weights, static_refs, refs) = (&all_refs.weights, &all_refs.statics, &all_refs.funcs);
    let used = owner.iter().max().map_or(1, |&u| u + 1);
    let mut units: Vec<Unit> = (0..used).map(|_| Unit::default()).collect();
    // An imported function (vir.rs invariant 11) is defined by no unit: every unit that refers
    // to it declares it.
    let imported: Vec<bool> = (program.funcs.iter())
        .enumerate()
        .map(|(i, f)| f.linkage == vir::Linkage::Import || ready.is_some_and(|r| r.functions[i]))
        .collect();
    // A library unit imports no body of the root module's (`own_code`): an edit of the program
    // would change the library unit's module too.
    let own = own_code(program).unwrap_or_default();
    let is_own = |f: usize| own.get(f).copied().unwrap_or(false);
    for (i, &u) in owner.iter().enumerate() {
        if !imported[i] {
            units[u].defines.push(i);
        }
    }
    let mut exported = ready.map_or(vec![false; n], |r| r.named.clone());
    let mut static_owner: Vec<Option<usize>> = vec![None; n_statics];
    let mut static_shared = vec![false; n_statics];
    for (u, unit) in units.iter_mut().enumerate() {
        // Functions whose bodies this unit contains: its own, then the imported ones.
        let mut bodies: BTreeSet<usize> = unit.defines.iter().copied().collect();
        let mut imports = BTreeSet::new();
        // A caller's other-unit callee whose body may be copied in (not this unit's, not an
        // import's, not an own body into a library unit, not one marked `@noInline`, whose copy
        // LLVM could not inline and which would only tie this unit's module to it).
        let importable = |f: usize, callee: usize| {
            owner[callee] != u
                && !imported[callee]
                && !(is_own(callee) && !is_own(f))
                && program.funcs[callee].inline != vir::Inline::Never
        };
        for &f in &unit.defines {
            let small_caller = weights[f] <= IMPORT_CALLER_WEIGHT;
            for (&callee, &sites) in &refs[f].calls {
                let limit = if split.get(callee).copied().flatten() == Some(u) {
                    SPLIT_IMPORT_WEIGHT
                } else if small_caller
                    && sites >= REPEATED_SITES
                    && (IMPORT_WEIGHT + 1..=REPEATED_IMPORT_WEIGHT).contains(&weights[callee])
                    && numeric_leaf(&program.funcs[callee])
                {
                    REPEATED_IMPORT_WEIGHT
                } else {
                    IMPORT_WEIGHT
                };
                let small = (small_caller && weights[callee] <= limit)
                    || weights[callee] <= TINY_IMPORT_WEIGHT;
                if (small || always_inline(program, callee)) && importable(f, callee) {
                    imports.insert(callee);
                }
            }
        }
        // `@inline` asks for the body at every call, so an `@inline` callee is copied into every
        // unit that calls it, whatever the caller's weight, with the `@inline` callees of the
        // bodies copied in (LLVM inlines them there too): a program that grows past one unit
        // keeps its calls of std's small entry points inlined (`heapAlloc` into a large `main`,
        // #3097: race_select +4.4% instructions as two units).
        let mut todo: Vec<usize> = imports.iter().copied().collect();
        while let Some(f) = todo.pop() {
            for &callee in refs[f].calls.keys() {
                if always_inline(program, callee) && importable(f, callee) && imports.insert(callee)
                {
                    todo.push(callee);
                }
            }
        }
        if let Some(ready) = ready {
            let of: Vec<usize> = unit.defines.iter().chain(&imports).copied().collect();
            imports.extend(ready.beside(program, all_refs, &of));
        }
        bodies.extend(&imports);
        let mut statics = BTreeSet::new();
        let mut pending: Vec<usize> = bodies
            .iter()
            .flat_map(|&f| refs[f].statics.iter().copied())
            .collect();
        while let Some(s) = pending.pop() {
            if statics.insert(s) {
                pending.extend(static_refs[s].statics.iter().copied());
            }
        }
        let referenced: BTreeSet<usize> = bodies
            .iter()
            .flat_map(|&f| refs[f].funcs())
            .chain(statics.iter().flat_map(|&s| static_refs[s].funcs()))
            .collect();
        for &f in &referenced {
            if owner[f] != u {
                exported[f] = true;
            }
        }
        unit.declares = referenced
            .into_iter()
            .filter(|f| (owner[*f] != u || imported[*f]) && !imports.contains(f))
            .collect();
        unit.imports = imports.into_iter().collect();
        for s in statics {
            if copied_per_unit(&program.statics[s]) {
                static_owner[s].get_or_insert(u);
                unit.statics.push(s);
                continue;
            }
            match static_owner[s] {
                None => {
                    static_owner[s] = Some(u);
                    unit.statics.push(s);
                }
                Some(_) => {
                    static_shared[s] = true;
                    unit.static_imports.push(s);
                }
            }
        }
    }
    own_exported_statics(
        program,
        static_refs,
        owner,
        &imported,
        &mut units[0],
        &mut static_owner,
        &mut static_shared,
        &mut exported,
        ready,
    );
    let shared = Shared {
        funcs: exported,
        statics: static_shared,
        small: vec![],
    };
    Plan { units, shared }
}

/// Is `data` a static every unit that uses it defines a copy of its own (`private`), rather than
/// one unit defining it for all (`hidden`, the others copying it `available_externally`)? Only one
/// lowering says has no meaning in its address (`address_free`: a string's text, a table of
/// numbers), and that refers to nothing else. A unit's module then doesn't depend on which other
/// units use it: one copy for all made a library unit's string `hidden` once the program's own
/// code used it too (a first module-level `let` makes std's module-state hooks live, with their
/// messages), and recompiled that unit (#2943).
pub(crate) fn copied_per_unit(data: &vir::StaticData) -> bool {
    data.address_free && data.relocs.is_empty() && data.linkage == vir::Linkage::Internal
}

/// An `Export` static (vir.rs invariant 13) is defined by the program even when none of its
/// bodies reach it: other objects of the link use it (the std cache's served functions, whose
/// bodies are gone). Unit 0 defines each such static and what its relocations reach that no
/// unit defines; it declares the functions they name, which become shared.
#[allow(clippy::too_many_arguments)]
fn own_exported_statics(
    program: &vir::Program,
    static_refs: &[Refs],
    owner: &[usize],
    imported: &[bool],
    unit: &mut Unit,
    static_owner: &mut [Option<usize>],
    static_shared: &mut [bool],
    exported: &mut [bool],
    ready: Option<&ready::Linked>,
) {
    // (What other objects name is the link's one copy too.)
    for s in ready.iter().flat_map(|r| &r.statics) {
        static_shared[*s] = true;
    }
    let named = |s: usize| ready.is_some_and(|r| r.statics.contains(&s));
    let mut pending: Vec<usize> = (0..program.statics.len())
        .filter(|&s| {
            (program.statics[s].linkage == vir::Linkage::Export || named(s))
                && static_owner[s].is_none()
        })
        .collect();
    if pending.is_empty() {
        return;
    }
    let mut placed = BTreeSet::new();
    while let Some(s) = pending.pop() {
        // Each unit that uses it has its own.
        if copied_per_unit(&program.statics[s]) {
            static_owner[s].get_or_insert(0);
            if !unit.statics.contains(&s) {
                unit.statics.push(s);
            }
            continue;
        }
        match static_owner[s] {
            None => {
                static_owner[s] = Some(0);
                unit.statics.push(s);
            }
            Some(0) => {}
            Some(_) => {
                if !unit.static_imports.contains(&s) {
                    static_shared[s] = true;
                    unit.static_imports.push(s);
                }
                continue;
            }
        }
        if placed.insert(s) {
            pending.extend(static_refs[s].statics.iter().copied());
        }
    }
    let mut declares: BTreeSet<usize> = unit.declares.iter().copied().collect();
    for &s in &placed {
        for f in static_refs[s].funcs() {
            if owner[f] != 0 || imported[f] {
                exported[f] |= !imported[f];
                if !unit.imports.contains(&f) {
                    declares.insert(f);
                }
            }
        }
    }
    unit.declares = declares.into_iter().collect();
}

/// A helper on numbers or vectors. A failed check can still assemble a diagnostic
/// and stop. Accept only straight chains of calls ending in Unreachable for that.
fn numeric_leaf(f: &vir::Function) -> bool {
    use vir::Terminator::{Call, Unreachable};
    let number = |t: &vir::Ty| t.is_int() || t.is_float() || *t == vir::Ty::V128;
    if !number(&f.ret) || !f.params.iter().all(number) {
        return false;
    }
    for block in &f.blocks {
        if !matches!(block.term, Call { .. }) {
            continue;
        }
        let mut term = &block.term;
        // A cycle of calls never reaches Unreachable. This walk is bounded by the
        // import weight even on a function full of calls.
        for _ in 0..f.blocks.len() {
            let Call {
                next, unwind: None, ..
            } = term
            else {
                break;
            };
            let Some(successor) = f.blocks.get(next.0 as usize) else {
                return false;
            };
            term = &successor.term;
        }
        if !matches!(term, Unreachable) {
            return false;
        }
    }
    true
}

/// Whether function `f` of `program` is marked `@inline` (`vir::Inline::Always`).
fn always_inline(program: &vir::Program, f: usize) -> bool {
    program.funcs[f].inline == vir::Inline::Always
}

/// Size of a function for balancing: statements plus terminators.
fn weight(f: &vir::Function) -> usize {
    f.blocks.iter().map(|b| b.stmts.len() + 1).sum()
}
