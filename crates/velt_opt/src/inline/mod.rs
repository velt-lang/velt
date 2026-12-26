//! Inliner: bottom-up over the call graph's SCCs, so each callee is already optimized (and
//! has its own small callees inlined) before its callers consider it. Direct calls are
//! inlined when the callee is
//! - trivial (cost ≤ `TRIVIAL_COST`) — always, it rarely grows code;
//! - internal, called from exactly one site and not address-taken (it is deleted afterwards,
//!   so there is no growth) — up to `ONCE_COST`;
//! - small (cost ≤ `SMALL_COST`, or ≤ `LEAF_COST` for a leaf, which calls nothing but
//!   functions that never return: `readVarint`, a byte reader with bounds checks) — while the
//!   program-wide growth `Budget` lasts;
//! - called from a loop of the caller (cost ≤ `LOOP_COST`) — while the budget lasts: the hot
//!   paths of a program are its loops, and a call per iteration costs the call and whatever the
//!   callee keeps in memory across it. (The standard library's caller-tracking functions get an
//!   instance per call site, track_caller.rs in velt_vir, so they meet the single-site rule;
//!   this rule gives every program's loops the same, its own modules' functions included.)
//!   A call that came into the loop with an inlined body, not one the caller's loop makes
//!   itself, is inlined only up to `NESTED_LOOP_COST`, unless it passes a static (a literal key
//!   the callee's tests fold, `passes_static`): the callee already chose which of its own
//!   callees to take when it was optimized, and taking the rest again at the loop limit made a
//!   17-line row parser 16 times its size (`Number`, 910 statements, twice, through the
//!   `integer` helper its loop calls, #2707). The caller remembers which callees came into its
//!   loops that way (`Budget::brought`). In the pipeline's later rounds, where every block is the
//!   caller's own, the calls of such a callee that has a loop of its own keep the nested limit
//!   (#4336): that callee does its work in its loop, so the call is paid once per run of it,
//!   and a copy of it adds a loop's worth of code to the caller's (`bench/counted_records`: 27%
//!   fewer instructions). Two kinds keep the loop limit then, as before:
//!   - a call of a callee without a loop, a step of the caller's loop (`jsPow`, 545, which a
//!     `pow` hook brings into a loop: 5% fewer instructions inlined);
//!   - a call that passes a constant (`consts::Consts`: a flag, a closure), which the copy folds
//!     (`mapWide(s, true, 97_u8)`; a sort's `mergeRuns` given its comparator, which calls it
//!     directly once inlined; through the closure, `sort_named` ran 37% more instructions).
//!
//!   A caller inherits what came into the loops of a callee it inlines (`main`, called once, into
//!   `velt_main`).
//!
//! In a program up to `BUDGET_KNEE`, every function outside the root module (std's, a package's,
//! another module's, glue: `budget::local`) has an allowance of its own: it may grow by its size
//! plus `LOCAL_SLACK`, and its calls in loops by `LOCAL_LOOPS` more (a reader std generates for the
//! program's types by `GENERATED_GROWTH` times its size plus `GENERATED_SLACK`, wherever its calls
//! are), so what is inlined into it depends on it and its callees only, and it compiles the same in
//! every build: an edit of the entry file leaves the library's code and its codegen units as they
//! were (#2943; with one allowance for all, the first code visited spent it, and a few more live
//! std functions changed 36 library functions of todo-api). Past the knee, every function shares
//! the program's budget (`Budget::spends_own`), so an edit of the entry file changes library
//! functions too. The functions that share it: a program up to `BUDGET_KNEE` may at most double in size, plus `BUDGET_SLACK`;
//! past it, by `BUDGET_PAST_KNEE` of the rest. Callers are visited bottom-up, so spent first come,
//! first served, the first ones (deep library code, glue) could spend it all before a program's own
//! code, nearer the top, got a turn (#2753). So a round whose calls could want more than is left
//! sets aside for each of the program's own functions what it wants (`wants`: the calls in its body
//! that would be charged, of the program's own callees and of the library's up to `SHARE_COST`,
//! each at the size it will have when the caller is visited, with what its own visit inlines; a
//! bigger library callee is more often a slow path than a hot loop's step, while a program's own
//! function that its loop calls is the step it wrote: unionfind's `union`, 359 with its path
//! compression), and when they want more than is left, no more than a level set so that what is set
//! aside adds up to it (a max-min fair share, `Budget::share`). A caller may spend what is set
//! aside for it and whatever no caller still to come has set aside, so what one leaves unspent goes
//! to the next: a hot loop that wants little gets it whatever else the program holds, and only
//! callers wanting more than the level wait for what others leave. (Library functions spend their
//! own allowances, so nothing is set aside for them; when they shared this budget, setting aside
//! for them too moved it from the instances whose inlined code folds away to those whose code
//! stays, `bench/btree`: the `u64` map's internals to the `string` map's, 14% more code for the
//! same budget, and 10% more to build.) `wants` is an estimate, not a bound (one called once
//! becomes free, a callee's growth is what its own visit would inline with the budget unlimited,
//! and the calls an inlined body brings along are not counted), so a program whose own functions'
//! wants fit is inlined as first come, first served would only as far as the estimate is right.
//!
//! A call that `heap_sroa`'s known vtables made direct in the round before (`devirt`: the drop or
//! a getter of an object that would be replaced but for that call, `Budget::made_direct`) is
//! inlined up to `LOOP_COST` without charging the budget. Inlining it is what lets the next round
//! replace the object, so whether that happens must not hang on what the code visited before
//! spent: the glue of a std that grew by a few functions took the last of the budget and kept a
//! loop's `DataView` on the heap. Only the calls through those objects' vtables qualify, at most
//! one or two per object.
//!
//! A callee's size leaves out the blocks that only lead out of it with an error
//! (`error_exits`) where it is held to a limit; what the budget is charged, the caller's size and
//! the program's count them. One that only throws is as cold as one that never returns.
//!
//! Functions that never return normally (panic helpers, and `never` functions that throw) are
//! never inlined: their calls are cold. A `@cold` function (`Function::rare`), whose calls are
//! rare but return, is inlined only where it is trivial (`TRIVIAL_COST`), as LLVM's inliner
//! treats a call of a `cold` function.
//!
//! std's markers override the rules (`Function::inline`): a function marked `@noInline`
//! (`Inline::Never`, #1884) is never inlined, and one marked `@inline` (`Inline::Always`) is
//! inlined at every call site, whatever its size and the caller's, without charging the budget:
//! std puts it only on small entry points whose callers are hot. Sema rejects `@inline` on a
//! recursive function; should one reach here, the recursion rules below still apply to it. A gated
//! function (`Function::target`) is never inlined into a function of another target, or into an
//! ordinary one; an ordinary function may be inlined into a gated one.
//! Recursive functions (members of a cycle) are never inlined within their cycle (that would
//! not terminate). Into a loop of an outside caller, a small one (cost ≤ `RECURSIVE_COST`) is
//! inlined once: the calls back into its cycle that its body brings along stay calls, in that
//! round (the blocks an inlined body adds remember the cycles they came from) and in later
//! rounds (a caller remembers the cycles it has a copy of, `Budget::cycles`). So a mutual
//! recursion that is rare in practice (`Cursor.int` converting a REAL through `real`, which
//! converts the other types through `int`) does not keep its hot entry out of the loops that
//! call it, without unrolling the recursion. A function that calls itself recurses in earnest
//! (divide and conquer, a tree walk: a copy of its entry saves one call of many) and stays a
//! call, as does recursive glue (drop glue of a type that can hold itself), which runs where a
//! last reference goes away. Elsewhere, and past that size, a copy would only add to a body
//! that stays for the calls from the cycle.
//!
//! Signatures stay scalar-only because parameters simply become caller locals; aggregates keep
//! travelling by pointer.

mod budget;
mod consts;
mod error_exits;
pub(crate) mod helpers;
pub(crate) mod hints;
mod splice;
mod statics;

pub(crate) use budget::Budget;
use consts::{any_constant, call_args, keeps_nested, Consts};
pub(crate) use error_exits::is_result;
use error_exits::{cost_without_errors, only_throws};
use helpers::GENERATED_STD;
pub(crate) use helpers::{run_helpers, run_helpers_into, run_helpers_where, std_forwarders};
use statics::passes_static;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{
    Callee, FuncId, Function, Inline, Intrinsic, Program, Rvalue, Stmt, Terminator,
};

use crate::callgraph::{direct_calls, CallGraph};
use crate::scc::on_cycle;
use crate::visit::successors;

/// Callees at most this big are always inlined.
const TRIVIAL_COST: u64 = 8;
/// Callees at most this big are inlined while the growth budget lasts.
pub const SMALL_COST: u64 = 40;
/// Leaf callees (no calls but of functions that never return) at most this big count as small:
/// the call is all they add, and inlined, what they compute (a decoded value and its length
/// returned through memory) becomes locals of the caller.
const LEAF_COST: u64 = 120;
/// Single-call-site internal callees at most this big are inlined.
const ONCE_COST: u64 = 2_000;
/// Callees called from a loop at most this big are inlined while the growth budget lasts.
const LOOP_COST: u64 = 1_000;
/// ...and those an inlined body brought into the loop, at most this big unless the call passes a
/// static ([`passes_static`]; module docs): room for a JSON reader's steps (145 to 317), not for
/// `Number` (910), a regex test (502) or `RegExp.execAt` (358). On the generated 3k-line
/// application of #2707, clang retires 10.8% fewer instructions (76.3 G to 68.1 G).
const NESTED_LOOP_COST: u64 = 350;
/// Calls of the library's callees at most this big are what a function's share of the budget is
/// set aside for, with those of the program's own at any size ([`wants`]): a hot loop's steps
/// (`Map.get` with its lookup, 123; a module's state, 78), not a slow path such as `Map.set`'s
/// grow path (929), whose call in the loop competes first come, first served as before. Set aside
/// for, it made `bench/structs/mapkey_flat` run 3% slower.
const SHARE_COST: u64 = 350;
/// Recursive callees at most this big are inlined into loops of outside callers (while the
/// growth budget lasts).
const RECURSIVE_COST: u64 = 200;
/// Callers are not grown past this size (keeps compile time and register pressure sane).
pub const CALLER_LIMIT: u64 = 10_000;
/// Growth allowed on top of the program's size: the program may at most double, plus this.
const BUDGET_SLACK: u64 = 2_000;
/// Growth allowed a library function (`budget::local`): its size plus `LOCAL_SLACK` for any
/// call, and `LOCAL_LOOPS` more for its calls in loops. Each function's code then grows about as
/// much as it did when the library shared the program's budget, which a large program spends
/// before most of its library is visited: velt_opt's passes after inlining work on that code in
/// every build, warm ones too: with a flat allowance of `LOOP_COST`, examples/apps/todo-api's
/// warm release build retired 7.7% more instructions than with the shared budget. Held to its
/// size plus 120 with nothing more for loops, bench/set_algebra ran 10% more instructions; with
/// 40 for any call (not its size) and `LOOP_COST` in loops, bench/stdport/bigint_keys 5% more;
/// with its size plus 40, bench/async/timers_due_join 3.2% more; with 80, the warm build 3.1%.
/// With `LOOP_COST / 2` in loops, the scheduler's `drain` spent it on its first callees and kept
/// `node.run` a call: bench/async/race_small ran 5.2% more instructions than with `LOOP_COST`.
const LOCAL_SLACK: u64 = 50;
const LOCAL_LOOPS: u64 = LOOP_COST;
/// ...and a reader std generates for a program's types (`<generated>/std/…`, `GENERATED_STD`):
/// `GENERATED_GROWTH` times its size plus `GENERATED_SLACK`. Such a reader is the hot loop of the
/// program that asks for it and takes a number reader and a scanner's steps into it (`readJson`
/// of bench/json/parse_object grows to three times its size); held to `LOOP_COST`, that row
/// ran 3% more instructions and bench/json/parse_typed 3.3%.
const GENERATED_GROWTH: u64 = 2;
const GENERATED_SLACK: u64 = 2 * LOOP_COST;
/// Programs up to this size (the sum of their functions' `cost`) may double ([`Budget`]).
const BUDGET_KNEE: u64 = 64_000;
/// ...and past it they grow by this share of the rest (numerator, denominator): `bench/fetch`'s
/// loopback client, 355,000, builds 18% less LLVM IR and runs 1.1% more instructions.
const BUDGET_PAST_KNEE: (u64, u64) = (1, 4);

/// Size estimate: statements plus terminators.
pub(crate) fn cost(func: &Function) -> u64 {
    let stmts = func
        .blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .filter(|s| !matches!(s, Stmt::Nop))
        .count();
    (stmts + func.blocks.len()) as u64
}

/// `func`'s cleanup pads (vir.rs invariant 14): per block, whether only an unwind edge reaches it
/// and so it runs only while a panic unwinds through the frame. `None` without unwind edges (every
/// function of a program that doesn't catch).
pub(crate) fn pad_blocks(func: &Function) -> Option<Vec<bool>> {
    let unwind = |t: &Terminator| match t {
        Terminator::Call {
            unwind: Some(u), ..
        } => Some(u.0 as usize),
        _ => None,
    };
    let pads: Vec<usize> = func.blocks.iter().filter_map(|b| unwind(&b.term)).collect();
    if pads.is_empty() {
        return None;
    }
    // The blocks the entry reaches through normal edges; then, from the pads, those it doesn't.
    let n = func.blocks.len();
    let mut normal = vec![false; n];
    let mut work = vec![0];
    while let Some(b) = work.pop() {
        if b < n && !normal[b] {
            normal[b] = true;
            let t = &func.blocks[b].term;
            let u = unwind(t);
            work.extend(
                (successors(t).into_iter().map(|s| s.0 as usize)).filter(|s| Some(*s) != u),
            );
        }
    }
    let mut pad = vec![false; n];
    work = pads;
    while let Some(b) = work.pop() {
        if b < n && !normal[b] && !pad[b] {
            pad[b] = true;
            work.extend(
                successors(&func.blocks[b].term)
                    .into_iter()
                    .map(|s| s.0 as usize),
            );
        }
    }
    Some(pad)
}

/// [`cost`] without `func`'s cleanup pads ([`pad_blocks`]); a function without unwind edges has
/// its [`cost`].
pub(crate) fn hot_cost(func: &Function) -> u64 {
    let Some(pad) = pad_blocks(func) else {
        return cost(func);
    };
    let hot = (func.blocks.iter().zip(&pad)).filter(|(_, p)| !**p);
    let stmts: usize = (hot.clone())
        .map(|(b, _)| b.stmts.iter().filter(|s| !matches!(s, Stmt::Nop)).count())
        .sum();
    (stmts + hot.count()) as u64
}

/// The level that shares `pool` among callers wanting `wants`: each gets what it wants up to the
/// level, and what they get adds up to `pool`. `None` when what they want fits.
fn level(wants: &[u64], pool: u64) -> Option<u64> {
    if wants.iter().sum::<u64>() <= pool {
        return None;
    }
    let mut wants: Vec<u64> = wants.iter().copied().filter(|&w| w > 0).collect();
    wants.sort_unstable();
    let (mut left, mut n) = (pool, wants.len() as u64);
    for w in wants {
        // Every caller from here on wants at least `w`: if that is more than an equal split of
        // what is left, the split is the level.
        if w.saturating_mul(n) > left {
            return Some(left / n);
        }
        left -= w;
        n -= 1;
    }
    None
}

/// Inline call sites across the program; returns whether anything was inlined. Into the functions
/// `served` names too, but their bodies get no pass after it (`crate::optimize_served`).
pub(crate) fn run(program: &mut Program, budget: &mut Budget, served: crate::Served) -> bool {
    let (mut state, sccs) = round(program);
    state.made_direct = std::mem::take(&mut budget.made_direct);
    let wants = wants(program, &mut state, budget, &sccs);
    budget.share(wants);
    let (mut changed, appends) = (false, crate::append_versions::appends(&program.funcs));
    for scc in &sccs {
        for &caller in scc {
            budget.visit(caller);
            if inline_into(program, caller, &mut state, budget) {
                changed = true;
                if !served.optimizes(&program.funcs[caller.0 as usize]) {
                    continue;
                }
                // Its callees' reads of its `frozen` params are its own now, while it still
                // has the params: read them once before it is inlined into its own callers.
                let f = &mut program.funcs[caller.0 as usize];
                crate::frozen::run(&program.aggs, f);
                // Checks of inlined callees (a node read through helpers) and the caller's own
                // range check are in one function now, while its frozen params still name the
                // array lengths, and while it is small: a slow path inlined into it (`union`'s
                // `findSlow`) no longer hides, behind a call, that its checked indices and the
                // array's length stay what they were.
                crate::bounds::run_with(&program.aggs, &appends, f);
            }
        }
    }
    changed
}

/// A round's view of the call graph: its state for [`decide`], and the SCCs bottom-up.
fn round(program: &Program) -> (State, Vec<Vec<FuncId>>) {
    let graph = CallGraph::of(program);
    let mut scc_of = vec![0usize; program.funcs.len()];
    let sccs = graph.sccs_bottom_up();
    for (i, scc) in sccs.iter().enumerate() {
        for f in scc {
            scc_of[f.0 as usize] = i;
        }
    }
    let calls_itself: Vec<bool> = (0..program.funcs.len())
        .map(|f| graph.callees[f].contains(&FuncId(f as u32)))
        .collect();
    let recursive = (0..program.funcs.len())
        .map(|f| sccs[scc_of[f]].len() > 1 || calls_itself[f])
        .collect();
    let state = State {
        loops: vec![],
        has_loop: vec![None; program.funcs.len()],
        recursive,
        calls_itself,
        scc_of,
        call_sites: graph.call_sites.clone(),
        address_taken: graph.address_taken,
        made_direct: FxHashMap::default(),
    };
    (state, sccs)
}

struct State {
    /// Per function, its blocks' [`loop_blocks`], when this round's `wants` computed them, for
    /// `inline_into` to take: a function's body doesn't change before it is visited.
    loops: Vec<Option<Vec<bool>>>,
    /// Per function, whether it has a loop, once asked this round; forgotten when its visit
    /// changes it ([`keeps_nested`]).
    has_loop: Vec<Option<bool>>,
    recursive: Vec<bool>,
    /// Per function, whether it calls itself directly.
    calls_itself: Vec<bool>,
    /// Per function, its SCC (this round's numbering).
    scc_of: Vec<usize>,
    /// Count of direct call sites per function at the round's start, below the knee not updated
    /// as bodies are copied (`Budget::count_copy`): a live count depends on which callers the
    /// round visited first (a callee's second caller found it called once after the first inlined
    /// it), and the visit order moves with code anywhere in the program, so an edit of the entry
    /// file changed what library functions inlined (#2943) and their code missed the cache.
    call_sites: Vec<u32>,
    address_taken: Vec<bool>,
    /// This round's [`Budget::made_direct`].
    made_direct: FxHashMap<FuncId, Vec<FuncId>>,
}

/// How a call site gets inlined (decides whether the budget is charged).
enum Decision {
    Free,
    Charged(u64),
}

/// Where a call site is, for [`decide`].
struct Site<'a> {
    caller: FuncId,
    caller_cost: u64,
    in_loop: bool,
    /// The call came with an inlined body: the caller does not make it itself.
    nested: bool,
    /// The call passes a static (a string literal, a table): see [`passes_static`].
    passes_static: bool,
    /// Recursive functions whose inlined bodies the call came with (this round).
    from: &'a [FuncId],
    /// What the caller may still be charged ([`Budget::room`]).
    room: u64,
    /// The callee's size: its [`cost_without_errors`], or in [`wants`] the size it will have by
    /// then.
    size: u64,
    /// What a copy of it adds, its ways out with an error too: what the budget is charged.
    adds: u64,
    /// In [`wants`], whether the callee will be a leaf by then ([`is_leaf`] once its own visit
    /// has inlined its calls); `None`: as its body is now.
    leaf: Option<bool>,
}

fn decide(
    state: &State,
    program: &Program,
    callee: FuncId,
    site: &Site,
    budget: &Budget,
) -> Option<Decision> {
    let ci = callee.0 as usize;
    let target = program.funcs.get(ci)?;
    if target.blocks.is_empty() || never_returns(target) || target.inline == Inline::Never {
        return None;
    }
    // Module state's functions (`_Gmodule_…`, velt_vir's lower/module_state.rs: its lookup,
    // `MODULE_STATE`, and the block's allocation at start-up) name the program's module state
    // descriptor, whose contents every module `let` changes: they stay calls, to the program's
    // own codegen unit, so that the library code reaching module state and the start-up code
    // compile the same whatever the program declares (#2943). `module_state` caches the
    // lookup's calls as it does the hook's, and LLVM still inlines them into a program built as
    // one unit.
    if target.symbol.starts_with("_Gmodule_") {
        return None;
    }
    let recursive = state.recursive[ci];
    if recursive {
        // One that calls itself (divide and conquer, a tree walk) recurses in earnest: a copy of
        // its entry saves one call of many, so it stays a call. So does recursive glue (`_G…`:
        // drop glue, recursive through the types it frees), which runs where a last reference
        // goes away.
        if state.calls_itself[ci] || target.symbol.starts_with("_G") {
            return None;
        }
        // Not within its cycle, and once per caller (module docs).
        let cycle = state.scc_of[ci];
        let same = |f: &FuncId| state.scc_of.get(f.0 as usize) == Some(&cycle);
        let had = budget
            .cycles
            .get(&site.caller)
            .is_some_and(|c| c.iter().any(same));
        if state.scc_of[site.caller.0 as usize] == cycle || had || site.from.iter().any(same) {
            return None;
        }
    }
    let size = site.size;
    let always = target.inline == Inline::Always && !recursive;
    if !always && only_throws(program, target) {
        return None;
    }
    let trivial = size <= TRIVIAL_COST && site.adds <= SMALL_COST;
    if trivial || always {
        return Some(Decision::Free);
    }
    // `@cold`: its calls are rare, so a copy only grows the hot code around them.
    if target.rare {
        return None;
    }
    if site.caller_cost + site.adds > CALLER_LIMIT {
        return None;
    }
    // A call the round before made direct through a known vtable (an object's drop, a getter):
    // inlined, the object can be replaced, whatever the rest of the program spent (module docs).
    let made_direct = (state.made_direct.get(&site.caller)).is_some_and(|c| c.contains(&callee));
    if made_direct && !recursive && size <= LOOP_COST {
        return Some(Decision::Free);
    }
    let once = target.linkage == velt_vir::vir::Linkage::Internal
        && !recursive
        && state.call_sites[ci] == 1
        && !state.address_taken[ci];
    // Its cleanup pads (a program that catches) don't count here: the copy replaces the callee,
    // and what it adds to the caller's hot code is the rest (`hot_cost`).
    if once && hot_cost(target) <= ONCE_COST {
        return Some(Decision::Free);
    }
    if recursive {
        // A copy of a recursive function adds to its body, which stays: only a small entry
        // called from a loop is worth one (module docs).
        let ok = site.in_loop && size <= RECURSIVE_COST && size <= site.room;
        return ok.then_some(Decision::Charged(size));
    }
    let limit = if site.in_loop && site.nested && !site.passes_static {
        NESTED_LOOP_COST
    } else if site.in_loop {
        LOOP_COST
    } else if size > SMALL_COST && site.leaf.unwrap_or_else(|| is_leaf(program, target)) {
        LEAF_COST
    } else {
        SMALL_COST
    };
    (size <= limit && size <= site.room).then_some(Decision::Charged(size))
}

/// Whether `func` calls nothing but functions that never return (its checks' reports).
///
/// A math operation (`Intrinsic::Math`) counts as the call of its runtime function it was
/// lowered from before #1981, so this decides as it did then: taken as a leaf, a function like
/// `energy` in `bench/nbody.velt`, which divides by a `Math.sqrt`, is inlined into the caller
/// that holds the hot loop, which then runs 1% more instructions. Whether functions doing math
/// should be leaves is a decision of its own, to measure separately.
fn is_leaf(program: &Program, func: &Function) -> bool {
    leaf_unless(program, func, |_| false)
}

/// [`is_leaf`], where a call of a function that returns is no obstacle when `goes(block)`: in
/// [`wants`], a call its visit inlines, of a callee that is a leaf by then.
fn leaf_unless(program: &Program, func: &Function, goes: impl Fn(usize) -> bool) -> bool {
    let math = (func.blocks.iter().flat_map(|b| &b.stmts))
        .any(|s| matches!(s, Stmt::Assign(_, Rvalue::Intrinsic(Intrinsic::Math(_), _))));
    !math
        && func.blocks.iter().enumerate().all(|(bi, b)| match &b.term {
            Terminator::Call { callee, .. } => match callee {
                // An append at an array's length is the store's rare path: the function stays
                // a leaf, as it was when that store panicked (#4037).
                Callee::Func(f) => {
                    let g = program.funcs.get(f.0 as usize);
                    g.is_some_and(|g| never_returns(g) || is_append(g)) || goes(bi)
                }
                Callee::Extern(e) => program
                    .externs
                    .get(e.0 as usize)
                    .is_some_and(|e| e.noreturn),
                Callee::Ptr(_) => false,
            },
            _ => true,
        })
}

/// Whether `func` is an append at an array's length (`velt_vir::ARRAY_APPEND_PREFIX`).
pub(crate) fn is_append(func: &Function) -> bool {
    func.symbol.starts_with(velt_vir::ARRAY_APPEND_PREFIX)
}

/// Whether no call of `func` returns normally: no path through it returns (a panic helper such
/// as the out-of-bounds report), or it is declared `never` and returns only its error (a throw
/// helper such as `corrupt(what): never`, `Function::cold`). Such calls are cold, and inlining
/// them only bloats the hot code around them.
pub(crate) fn never_returns(func: &Function) -> bool {
    // A function imported from another unit has no body here: it may return.
    func.cold
        || (!func.blocks.is_empty()
            && !func
                .blocks
                .iter()
                .any(|b| matches!(b.term, Terminator::Return(_))))
}

/// Inline eligible calls in `caller`'s original blocks. Inlined bodies are not rescanned
/// (their callees were already considered when the callee itself was processed), except one
/// inlined into a loop: its calls are in the loop now, which the callee did not know.
fn inline_into(
    program: &mut Program,
    caller: FuncId,
    state: &mut State,
    budget: &mut Budget,
) -> bool {
    let fi = caller.0 as usize;
    let mut caller_cost = cost(&program.funcs[fi]);
    let local = budget.spends_own(&program.funcs[fi]);
    if local {
        let generated = program.funcs[fi].symbol.starts_with(GENERATED_STD);
        budget.enter(caller, caller_cost, generated);
    }
    // Per block: whether it is in a loop, and whether to scan it. Inlining appends the
    // callee's blocks, so the blocks before them keep their numbers.
    let mut in_loop = (state.loops.get_mut(fi))
        .and_then(Option::take)
        .unwrap_or_else(|| loop_blocks(&program.funcs[fi]));
    let mut scan = vec![true; in_loop.len()];
    // Per block: the recursive functions whose inlined bodies it came with.
    let mut from: Vec<Vec<FuncId>> = vec![vec![]; in_loop.len()];
    // Per block: whether it came with an inlined body.
    let mut nested = vec![false; in_loop.len()];
    // The recursive functions this caller gets copies of in this round.
    let mut copied: Vec<FuncId> = vec![];
    // The callees whose calls come into its loops with inlined bodies in this round: for later
    // rounds (`Budget::brought`); in this one, `nested` marks their blocks.
    let mut brought: FxHashSet<FuncId> = FxHashSet::default();
    // The caller's constant locals, once a call asks (`keeps_nested`). Only calls in its own
    // blocks ask, whose locals inlining doesn't assign again.
    let mut consts: Option<Consts> = None;
    let mut changed = false;
    let mut bi = 0;
    while bi < program.funcs[fi].blocks.len() {
        let here = bi;
        bi += 1;
        if !scan[here] {
            continue;
        }
        let Terminator::Call {
            callee: Callee::Func(callee),
            args,
            ..
        } = &program.funcs[fi].blocks[here].term
        else {
            continue;
        };
        let callee = *callee;
        let Some(target) = program.funcs.get(callee.0 as usize) else {
            continue;
        };
        // A gated function (`Function::target`, #1330) is compiled for its CPU extension and
        // runs only where the CPU has it: its body must not move into a function compiled
        // without (or for another) extension. An ordinary body may move into it: there it only
        // runs where the CPU has the extension.
        let elsewhere = !target.target.is_empty() && target.target != program.funcs[fi].target;
        if !splice::arity_matches(args, target) || elsewhere {
            continue;
        }
        // Only a nested call in a loop asks, and only of a callee the nested limit would refuse.
        let size = cost_without_errors(program, target);
        let between = size > NESTED_LOOP_COST && size <= LOOP_COST;
        let is_nested = nested[here]
            || (in_loop[here]
                && between
                && keeps_nested(program, state, budget, (caller, callee), args, &mut consts));
        let asks = in_loop[here] && is_nested && between;
        let passes_static = asks && passes_static(&program.funcs[fi], args);
        let site = Site {
            caller,
            caller_cost,
            in_loop: in_loop[here],
            nested: is_nested,
            passes_static,
            from: &from[here],
            room: budget.room(caller, local, in_loop[here]),
            size,
            adds: cost(target),
            leaf: None,
        };
        let Some(decision) = decide(state, program, callee, &site, budget) else {
            continue;
        };
        // What the callee's blocks come with: the call's own provenance, the callee if it is
        // recursive, and the recursive functions the callee has copies of.
        let mut brings = from[here].clone();
        if state.recursive[callee.0 as usize] {
            brings.push(callee);
        }
        if let Some(c) = budget.cycles.get(&callee) {
            brings.extend(c.iter().copied());
        }
        copied.extend(brings.iter().copied());
        if let Decision::Charged(size) = decision {
            budget.charge(caller, local, size, in_loop[here]);
        }
        let body = program.funcs[callee.0 as usize].clone();
        budget.count_copy(&mut state.call_sites, callee, &body);
        for nested in direct_calls(&body) {
            if in_loop[here] {
                brought.insert(nested);
            }
        }
        // What came into the callee's loops with inlined bodies comes into the caller's with it.
        brought.extend(budget.brought.get(&callee).into_iter().flatten().copied());
        let resume = splice::resume_extern(&program.externs);
        splice::inline_call(&program.aggs, &mut program.funcs[fi], here, &body, resume);
        // The callee's call-site hints come with its calls, and what they stand for
        // (`hints::settle`).
        for &g in &body.inline_calls {
            let had = program.funcs[fi].inline_calls.contains(&g);
            budget.carry_hint(caller, callee, g, had);
            if !had {
                program.funcs[fi].inline_calls.push(g);
            }
        }
        let grown = program.funcs[fi].blocks.len();
        in_loop.resize(grown, in_loop[here]);
        scan.resize(grown, in_loop[here]);
        from.resize(grown, brings);
        nested.resize(grown, true);
        caller_cost += cost(&body);
        changed = true;
    }
    if !copied.is_empty() {
        let mine = budget.cycles.entry(caller).or_default();
        for f in copied {
            if !mine.contains(&f) {
                mine.push(f);
            }
        }
    }
    if !brought.is_empty() {
        budget.brought.entry(caller).or_default().extend(brought);
    }
    if changed {
        state.has_loop[fi] = None;
    }
    changed
}

/// Per function that shares the budget (the root module's; past the knee every function's,
/// `Budget::spends_own`), what this round would charge it with the budget unlimited: the sizes of
/// the calls in its body that [`decide`] charges for, of the program's own callees and of the
/// library's up to `SHARE_COST`. Callers are visited bottom-up, so a callee has changed by then,
/// and is taken as it will be: at its size plus what its own visit inlines (`Map.get` with its
/// lookup) and what splicing that adds ([`splice::added`]: argument and return assignments), and a
/// leaf when its visit inlines its only calls (a node reader calling a helper), else a hot loop's
/// share falls short of the calls it was set aside for: one call of `union` in the second loop of
/// unionfind's `chain`, 12 short. All zero, which spares the work, when an estimate says the
/// round's calls fit what is left: every function's calls (the library's too) of callees up to
/// `SHARE_COST`, at their size when the round starts, though a grown callee counts more here. Not a
/// bound: one called once may become free, and an inlined body's calls aren't counted.
fn wants(program: &Program, state: &mut State, budget: &Budget, sccs: &[Vec<FuncId>]) -> Vec<u64> {
    let n = program.funcs.len();
    let most: u64 = (program.funcs.iter())
        .filter(|f| !budget.spends_own(f))
        .flat_map(direct_calls)
        .filter_map(|c| program.funcs.get(c.0 as usize))
        .map(|f| cost_without_errors(program, f))
        .filter(|&c| c <= SHARE_COST)
        .sum();
    if most <= budget.remaining {
        return vec![0; n];
    }
    state.loops = (program.funcs.iter())
        .map(|f| (!f.blocks.is_empty()).then(|| loop_blocks(f)))
        .collect();
    for (has, loops) in state.has_loop.iter_mut().zip(&state.loops) {
        *has = Some(loops.as_ref().is_some_and(|l| l.contains(&true)));
    }
    let mut wants = vec![0; n];
    // Per function, its size once visited.
    let mut grown: Vec<u64> = (program.funcs.iter())
        .map(|f| cost_without_errors(program, f))
        .collect();
    // Per function, its ways out with an error, which its size leaves out.
    let ways: Vec<u64> = (program.funcs.iter().zip(&grown))
        .map(|(f, g)| cost(f) - g)
        .collect();
    // Per function, whether it is a leaf once visited (a reader whose only call, of a helper,
    // its visit inlines): what `decide` will see when its callers are visited.
    let mut leaf: Vec<bool> = (program.funcs.iter())
        .map(|f| is_leaf(program, f))
        .collect();
    for &caller in sccs.iter().flatten() {
        let fi = caller.0 as usize;
        let func = &program.funcs[fi];
        let Some(in_loop) = &state.loops[fi] else {
            continue;
        };
        let caller_cost = cost(func);
        let (mut want, mut growth) = (0, 0);
        // The blocks whose call its visit inlines, of a callee that is a leaf by then.
        let mut goes = vec![false; func.blocks.len()];
        let mut consts: Option<Consts> = None;
        for (callee, bi) in calls(program, func) {
            let args = call_args(func, bi);
            let size = grown[callee.0 as usize];
            let nested = in_loop[bi]
                && size > NESTED_LOOP_COST
                && size <= LOOP_COST
                && budget.was_brought(caller, callee)
                && state.has_loop[callee.0 as usize] == Some(true)
                && !any_constant(args)
                && !consts.get_or_insert_with(|| Consts::of(func)).passed(args);
            let site = Site {
                caller,
                caller_cost,
                in_loop: in_loop[bi],
                nested,
                passes_static: false,
                from: &[],
                room: u64::MAX,
                size,
                adds: size + ways[callee.0 as usize],
                leaf: Some(leaf[callee.0 as usize]),
            };
            let target = &program.funcs[callee.0 as usize];
            let spliced = || splice::added(&program.aggs, func, bi, target);
            let decision = decide(state, program, callee, &site, budget);
            if decision.is_some() && leaf[callee.0 as usize] {
                goes[bi] = true;
            }
            match decision {
                Some(Decision::Charged(size)) => {
                    if size <= SHARE_COST || !library(target) {
                        want += size;
                    }
                    growth += size + spliced();
                }
                Some(Decision::Free) => growth += site.size + spliced(),
                None => {}
            }
        }
        grown[fi] += growth;
        leaf[fi] = leaf_unless(program, func, |bi| goes[bi]);
        if !budget.spends_own(func) {
            wants[fi] = want;
        }
    }
    wants
}

/// Whether `func` is the standard library's (its C exports too: `std_sched_worker` and the other
/// threads' entries are `@cExport("std_…")`) or generated glue (`_G…`: drop, clone, the closures'
/// environments), not the program's own code: a call of it past `SHARE_COST` counts in no
/// caller's share ([`wants`]).
fn library(func: &Function) -> bool {
    let s = &func.symbol;
    ["_V3std", GENERATED_STD, "std_", "_G"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// The direct calls in `func` that could be inlined into it (as [`inline_into`] filters them), with
/// their blocks.
fn calls<'a>(
    program: &'a Program,
    func: &'a Function,
) -> impl Iterator<Item = (FuncId, usize)> + 'a {
    (func.blocks.iter().enumerate()).filter_map(move |(bi, block)| {
        let Terminator::Call {
            callee: Callee::Func(callee),
            args,
            ..
        } = &block.term
        else {
            return None;
        };
        let target = program.funcs.get(callee.0 as usize)?;
        let gated_elsewhere = !target.target.is_empty() && target.target != func.target;
        (splice::arity_matches(args, target) && !gated_elsewhere).then_some((*callee, bi))
    })
}

/// Per block of `func`: whether it lies on a cycle of the control-flow graph (in a loop).
fn loop_blocks(func: &Function) -> Vec<bool> {
    let edges: Vec<Vec<usize>> = func
        .blocks
        .iter()
        .map(|b| successors(&b.term).iter().map(|s| s.0 as usize).collect())
        .collect();
    on_cycle(&edges)
}

#[cfg(test)]
mod tests;
