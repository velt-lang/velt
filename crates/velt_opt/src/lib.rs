//! VIR → VIR mid-level optimizer.
//!
//! Cranelift neither inlines nor does much scalar optimization, so this crate provides what
//! rustc's MIR passes plus LLVM's inliner would: the driver runs it after `velt_vir::lower`
//! (+ `verify`) and before `velt_codegen_cl::emit_object`.
//!
//! Passes (one module each; every pass keeps the VIR invariants from `vir.rs`):
//! - `gated_clones`: before the rounds, a gated function's calls of ordinary callees that check
//!   its CPU extension go to clones gated on it, where the check is `true` (#1330).
//! - `frozen`: before the rounds, from `inline` right after a function's callees are inlined
//!   into it (their reads of its params are its own then, while it still has the params; the
//!   loads then move with it into its own callers) and with `noalias` after the rounds, scalar
//!   fields behind `frozen`
//!   params (borrowed values, also ones holding atomics) that the function reads in a loop are
//!   loaded once on entry: nothing changes them during the call, not even atomic operations,
//!   fences or calls.
//! - `bounds`: in functions with `frozen` params, before the rounds (after a cleanup that gives
//!   `a || b` its two branches) and from `inline` once their callees are inlined, range checks
//!   that an earlier check proves (a node's whole range checked once, then words read at
//!   constant offsets in it) are decided, with no-wrap reasoning LLVM cannot do on Velt's
//!   wrapping integers; a frozen param's field (an array's length) is one value however often
//!   it is read, and the decided checks then go wherever the function is inlined. Once more
//!   before `append_versions`, in the functions that append: a write whose index an earlier
//!   check proves below the length (a swap of two elements just read) keeps no append path,
//!   since an append only grows a length.
//! - `inline`: bottom-up inlining of small / called-once direct callees.
//! - `const_fields`: constant fields of aggregate locals (closure code pointers) propagated
//!   into their reads, also through read-only pointers, plus cloning of callees that receive
//!   a known closure (specialization), so closure calls become direct calls.
//! - `vtable_loads`: loads of a new object's vtable pointer and of method slots of static
//!   vtables become constants, so `constfold` turns virtual calls on objects of a known class
//!   into direct calls.
//! - `fresh_words`: integers known to be in a new object are read as constants, so the test
//!   whether a string its constructor replaces owns a block goes away.
//! - `constfold`: sparse conditional constant propagation + folding, branch folding,
//!   devirtualization of calls through constant function pointers.
//! - `addr_forward`: places through a pointer that always holds `&a…` name `a…` directly.
//! - `heap_sroa`: heap objects that never escape the function (`new` of a small class whose
//!   methods were inlined) live in aggregate locals instead; no allocation, no free.
//! - `enum_sroa`: splits enum locals (a throwing callee's `Result` once inlined) used only
//!   through their tag and variant fields into one local per slot, so the payload is a value
//!   the scalar passes track.
//! - `struct_slots`: a small struct an inlined callee returned as a `V128` is the struct again,
//!   so `sroa` splits it.
//! - `sroa`: splits aggregate locals whose address is never taken into per-field locals.
//! - `copyprop`: forwards `a = b` copies of register-like scalar locals.
//! - `dce`: removes stores to never-read locals, then the locals themselves.
//! - `thread_tags`: a jump into a block that only tests a local aggregate's field (the tag of
//!   an inlined callee's `Result`) goes to the test's target directly when the jumping block
//!   stored a constant there, so each return of an inlined throwing callee continues on its own
//!   path.
//! - `decided_tests`: a case block of a switch that jumps to a test of the switched value goes
//!   where the test would (with a copy of the joining block's few statements), so the cases of an
//!   inlined `switch` on a tag skip the caller's test of the same tag.
//! - `simplify_cfg`: jump threading, unreachable-block removal, block merging, renumbering.
//! - `dead_funcs`: drops internal functions unreachable from exported ones.
//! - `append_versions`: once the rounds are done, a loop around a write that may append (an
//!   `_Garray_append_*` call) is copied, and the append leaves the original for the copy; of a
//!   large loop, and of a function with such writes outside loops, only what follows the write.
//! - `fits_pair`: once the rounds are done (inlining left `fits` as bare externs),
//!   `fits(a, j) && fits(b, j)` with the same lane type and index becomes one test against the
//!   smaller length, one exit test for a loop over two arrays.
//! - `module_state`: once the rounds are done, a function asks the runtime for the module state
//!   block once per slot range rather than at every access to a module-level `let` (#1571).
//! - `map_probe`: once the rounds are done, a `Map` probe (`lookup`, the key's string hash)
//!   that repeats an earlier one on the same map and an equal key reuses its result, so an
//!   inlined `m.set(k, (m.get(k) ?? 0) + 1)` probes once (#563).
//! - `borrowed_copies`: once the rounds are done, a string local that only reads a copy of a
//!   string (`const src = this.src`) borrows it instead of sharing it, when nothing can change
//!   the source while the copy's text is read: no `strClone` / `strDrop` pair (#1670). Before
//!   that, over the whole program callees first (`counted`), the same for counted pointers
//!   (`const data = this.db.data`, an array or class object): no increment and release when no
//!   call that may free such an object runs while the copy is used and it never escapes (#1715).
//! - `string_views`: right after it, the families that slice their strings (`rest = text;
//!   rest = rest.slice(n)`) start with a static view of a heap ASCII source instead of a clone,
//!   when the source stays alive and unchanged and no view can leave: slicing and dropping a
//!   view cost no call and no count (#3469, `borrowed_copies/views.rs`).
//! - `noalias`: once the rounds are done, scalar fields behind `noalias` params (modified arrays
//!   and structs) are kept in locals (loaded once, stored back around calls that receive the
//!   param), followed by one scalar cleanup round.
//! - `numrep`: after the rounds (so it also sees the fields `heap_sroa` and `sroa` turned into
//!   locals) and in debug builds, `f64` locals whose values are provably whole numbers within
//!   ±2^53 (intervals, integrality, NaN and `-0` facts, branch refinement, widening) become
//!   `i32`/`i64` locals computed with integer operations, and `i64` locals that only hold 32-bit
//!   values become `i32` (design #525, steps 1 and 2); a `number[]` that never leaves its
//!   function and only holds such values stores its elements as `i64` (#1599, step 5).
//! - `divisions`: after the rounds, signed divisions / remainders by constants whose dividend
//!   is provably non-negative or a multiple of the divisor become shifts, masks or unsigned ops.
//! - `frame_slots`: at the same point, scalar fields of an async frame that a poll function
//!   uses inside a loop are kept in locals (loaded on entry, stored back at every suspension).
//! - `whole_copies`: then, a struct built from every field of one that nothing changes (`strClone`)
//!   is copied whole, so that a wider read of the copy needn't wait for its stores.
//! - `dead_fills`: at the same point, the zero fill of a new object is dropped when every
//!   field is written after it before anything can read the object.
//! - `invariant_reads`: then, a read through object and array header pointers (a typed
//!   array's buffer, its bytes' length) inside a loop nest that writes no memory, calls
//!   nothing and tests only counters (no type test) is made once in front of the outermost such
//!   loop, each pointer tested for null first, so LLVM sees the bound of an inner loop's check
//!   defined outside every loop.
//! - `frozen_tests`: then, the test of a frozen mark (#3513, velt_vir `frozen_mark.rs`) inside a
//!   loop that calls no function of the program and sets no mark is made once in front of the
//!   loop, so a loop of element stores of a type the program freezes still vectorizes.
//! - `check_spans`: then, a chain of range checks of one array at constant offsets from one
//!   index (a node's words, `nd[cur]`, `nd[cur + 1]`, `nd[cur + 2]`) is tested once for its
//!   whole span, and a copy of the code between the checks runs without them where it fits.
//! - `switch_tables`: near the end, a switch whose arms only give constants loads its result from
//!   a table, so no jump is mispredicted.
//! - `cold_calls`: then, the calls of a function to one callee that never returns (the
//!   out-of-bounds report, a throw helper) become one call that the call sites jump to, so a
//!   small function with many checks stays cheap enough for LLVM to inline.
//! - `thrown_exits`: with it, the ways out with a callee's error that end the same become one.
//! - `null_exits`: after it, a call of a function that returns at once when a pointer it is
//!   passed points at null (every drop glue) first tests that pointer, so a null field or a
//!   value moved out costs no call, and none where the value is known.
//! - `shared_exits`: after that, the drop glue of a counted object counts down without saving
//!   registers: what drops its fields and frees it is a function of its own.
//! - `return_slots`: right before `null_exits`, a call whose result the function only returns
//!   writes it to the function's own return slot instead of a temporary, also where the callee may
//!   throw and its error is only passed on, so LLVM can make the call a jump.
//!
//! Every pass keeps `Function::locs` aligned with the statements it edits (`srclocs`).
//!
//! Shared analyses: `visit` (operand/place/successor traversal), `locals` (per-local usage),
//! `callgraph` (call graph + SCCs), `scc` (strongly connected components of any graph),
//! `fresh` (the code right after an allocation, while the new block is private).
//! `interp` (feature `interp`) is a reference interpreter used to check that optimization
//! preserves behaviour.

use std::collections::HashSet;

use velt_vir::vir;

mod addr_forward;
mod append_versions;
mod borrowed_copies;
mod bounds;
mod box_parts;
mod callgraph;
mod cast_exits;
mod char_cursor;
mod check_spans;
mod cold_calls;
mod const_fields;
mod constfold;
mod copyprop;
mod dce;
mod dead_fills;
mod dead_funcs;
mod debug_kept;
mod debug_plan;
mod decided_tests;
mod divisions;
mod dropped_zeros;
mod enum_sroa;
mod error_returns;
mod fits_pair;
mod frame_slots;
mod fresh;
mod fresh_words;
mod frozen;
mod frozen_reuse;
mod frozen_tests;
mod gated_clones;
mod heap_calls;
mod heap_sroa;
mod inline;
mod invariant_reads;
mod locals;
mod map_probe;
mod module_state;
mod noalias;
mod null_exits;
mod numrep;
mod parallel;
mod range_versions;
mod return_slots;
use velt_vir::scc;
mod shared_exits;
mod simplify_cfg;
mod srclocs;
mod sroa;
mod str_hooks;
mod struct_slots;
mod switch_tables;
mod thread_tags;
mod thrown_exits;
mod timings;
mod visit;
mod vtable_loads;
mod whole_copies;

pub use callgraph::used_externs;
pub use debug_kept::{
    debug_delta_heap_calls, optimize_debug_delta, optimize_debug_kept, DebugKept, Reader,
};
pub use debug_plan::{Asked, DebugPlan};
/// The inliner's caller limit and small-callee size, which the LLVM backend's caps on LLVM's
/// inlining mirror (`velt_codegen_llvm::inlining`, whose tests hold them equal).
pub use inline::{CALLER_LIMIT as INLINE_CALLER_LIMIT, SMALL_COST as INLINE_SMALL_COST};
pub use numrep::{dev::DevParams, Unnarrowed, Why as UnnarrowedWhy};
pub use timings::PassTimings;

/// Per function of `funcs`: is it one a debug build inlines into its callers ([`OptLevel::None`]):
/// the compiler's small helpers and std's trivial functions, whose calls never reach the backend.
pub fn debug_inlined(funcs: &[vir::Function]) -> Vec<bool> {
    let mut helpers = numrep::int32_helpers(funcs);
    // The push at an array's length (`append_versions`): inline, as lowering once wrote it.
    for (h, f) in helpers.iter_mut().zip(funcs) {
        *h |= inline::is_append(f);
    }
    inline::std_forwarders(funcs, &mut helpers);
    helpers
}

/// The `number` variables inside loops of the (optimized) `program` that stay doubles, with
/// why, per function symbol (`velt build --report numbers`).
pub fn number_report(program: &vir::Program) -> Vec<(String, Vec<Unnarrowed>)> {
    let env = numrep::Env::of(
        &program.externs,
        &program.funcs,
        &program.aggs,
        &program.statics,
    );
    program
        .funcs
        .iter()
        .map(|f| (f.symbol.clone(), numrep::unnarrowed(&env, f)))
        .filter(|(_, u)| !u.is_empty())
        .collect()
}

#[cfg(any(test, feature = "interp"))]
pub mod interp;

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod testkit;

#[cfg(test)]
mod import_tests;

/// The functions with code: the per-function passes leave a declaration (an `Import` without
/// a body, vir.rs invariant 11) alone.
fn with_bodies(funcs: &mut [vir::Function]) -> impl Iterator<Item = &mut vir::Function> {
    funcs.iter_mut().filter(|f| !f.blocks.is_empty())
}

/// The functions whose bodies the per-function passes leave alone ([`optimize_served`]): by
/// symbol, as functions are renumbered and cloned while the program is optimized.
#[derive(Clone, Copy, Default)]
pub(crate) struct Served<'a>(Option<&'a HashSet<String>>);

impl<'s> Served<'s> {
    /// Whether the per-function passes optimize `f`'s body.
    pub(crate) fn optimizes(self, f: &vir::Function) -> bool {
        self.0.is_none_or(|served| !served.contains(&f.symbol))
    }

    /// The functions of `funcs` with code ([`with_bodies`]) that the per-function passes
    /// optimize.
    fn bodies<'f>(
        self,
        funcs: &'f mut [vir::Function],
    ) -> impl Iterator<Item = &'f mut vir::Function> + use<'f, 's> {
        with_bodies(funcs).filter(move |f| self.optimizes(f))
    }
}

/// Remove the internal functions nothing exported reaches any more (`dead_funcs`), renumbering
/// the others: after functions were made declarations once optimized (veltc's std cache), what
/// only they called. Returns whether any were removed.
pub fn remove_unused_functions(program: &mut vir::Program) -> bool {
    dead_funcs::run(program)
}

/// [`remove_unused_functions`] once the functions' code is gone, by their `notes`: the new number of
/// each function (`None`: removed), if any was removed.
pub fn remove_unused_noted(
    program: &mut vir::Program,
    notes: &[velt_vir::notes::FnNotes],
) -> Option<Vec<Option<vir::FuncId>>> {
    dead_funcs::run_noted(program, notes)
}

/// How hard to optimize.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    /// Debug builds: only cheap passes (CFG simplification, the int32 helpers inlined,
    /// `numrep`, unused function removal).
    None,
    /// Release builds: the full pass pipeline.
    Speed,
}

/// Maximum number of rounds of the `Speed` pipeline; each round is cheap, and later rounds
/// mostly clean up what inlining exposed.
const MAX_ROUNDS: usize = 3;

/// Runs the pass pipeline in place. Output must satisfy velt_vir::verify.
pub fn optimize(program: &mut vir::Program, level: OptLevel) {
    optimize_timed(program, level, &mut PassTimings::new());
}

/// [`optimize`], adding each pass's time to `t` (for `velt build --timings`).
pub fn optimize_timed(program: &mut vir::Program, level: OptLevel, t: &mut PassTimings) {
    optimize_with(program, level, t, Served::default());
}

/// [`optimize_timed`] of a program whose functions `served` names become declarations once it is
/// optimized, their code linked from elsewhere (veltc's std cache: a release build's `@noInline`
/// std functions). Their bodies stay in the program for what the rest of it sees of them: the
/// inliner still inlines their callees into them, which spends its program-wide budget as without
/// them served, their calls count, and they keep alive what they call. The first per-function
/// pass, before inlining, works on them too (their bodies are small then, and the inliner's budget
/// starts from the sizes it leaves); after that none does (no `constfold`, `sroa`, `dce`,
/// `bounds`, …), as that work would be on code that is dropped. A clone made of one (`null_exits`,
/// `const_fields`) is the program's own, made from the body as it is then.
pub fn optimize_served(
    program: &mut vir::Program,
    level: OptLevel,
    t: &mut PassTimings,
    served: &HashSet<String>,
) {
    optimize_with(program, level, t, Served(Some(served)));
}

/// [`optimize_timed`], leaving the bodies of `served` to the inliner alone.
fn optimize_with(program: &mut vir::Program, level: OptLevel, t: &mut PassTimings, served: Served) {
    match level {
        OptLevel::None => {
            let plan = DebugPlan::new(program, t);
            plan.run_all(program, t);
        }
        OptLevel::Speed => {
            let disposes = borrowed_copies::counted::disposes(program);
            t.time("dead_funcs", || dead_funcs::run(program));
            t.time("gated_clones", || gated_clones::run(program));
            // Once before inlining as well: an array is still one value there, whose length
            // bounds the index loops over it (`numrep` knows a length is below 2^53); after
            // inlining, `sroa` splits it into locals the length fact no longer reaches.
            let env = numrep::Env::of(
                &program.externs,
                &program.funcs,
                &program.aggs,
                &program.statics,
            );
            let signatures = t.time("signatures", || callgraph::signatures(program));
            let fold = constfold::Program::of(&signatures);
            let aggs = &program.aggs;
            // Served bodies too: they are small before inlining, and the budget starts from the
            // sizes this pass leaves (`optimize_served`).
            each_function(with_bodies(&mut program.funcs), t, |t, func| {
                if t.time("numrep", || numrep::run(&env, func)) {
                    numrep_cleanup(aggs, func, t);
                }
                t.time("frozen", || frozen::run(aggs, func));
                if func.param_attrs.iter().any(|a| a.frozen) {
                    // `a || b` as two branches (threaded), the shape `bounds` reads facts from.
                    t.time("constfold", || constfold::run(&fold, func));
                    t.time("copyprop", || copyprop::run(func));
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                    t.time("bounds", || bounds::run(aggs, func));
                }
                false
            });
            t.time("error_returns", || error_returns::run(program));
            let mut budget = inline::Budget::for_program(program);
            let mut specs = const_fields::Specializations::default();
            for round in 0..MAX_ROUNDS {
                let done = speed_round(program, &mut budget, &mut specs, served, t);
                if !done.changed {
                    break;
                }
                // Calls the last round made direct through known vtables (`heap_sroa::devirt`)
                // get one more round, to be inlined and their objects replaced.
                if round + 1 == MAX_ROUNDS && done.vtables {
                    speed_round(program, &mut budget, &mut specs, served, t);
                }
            }
            // Carried call-site hints stand for one join each (`inline::hints`), settled while the
            // inliner's record of where they came from still names these functions.
            t.time("inline_hints", || budget.settle_hints(program));
            // What inlining left without callers, before the passes below go over every function.
            t.time("dead_funcs", || dead_funcs::run(program));
            // The loops around appends, once inlining has put them there, copied (module doc).
            let appends = append_versions::appends(&program.funcs);
            // The functions whose arrays are split again below: also one whose every append the next
            // pass finds unneeded, as its arrays' addresses are gone only then.
            let calling = append_versions::callers(&appends, &program.funcs, served);
            // First the element writes whose index is proven below the length, in the functions
            // that append: they keep no append path, so no loop is copied for them.
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if bounds::calls_append(&appends, func)
                    && t.time("bounds", || bounds::run_with(aggs, &appends, func))
                {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            let kinds = invariant_reads::Kinds::of(&program.aggs, &program.externs)
                .with_appends(appends.clone());
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("append_versions", || {
                    append_versions::run(&appends, (aggs, &kinds), func)
                }) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            // Then the appends to an array held in a local, now on the copies' paths only, inlined
            // as the push they are, so that the array is split into locals again (`sroa`) for
            // `numrep` and the rest. An array behind a pointer keeps the call.
            if calling.contains(&true) {
                let bodies = append_versions::bodies(&appends, &program.funcs);
                for (fi, _) in calling.iter().enumerate().filter(|(_, c)| **c) {
                    append_versions::fresh_addresses(&appends, &mut program.funcs[fi]);
                    let held = append_versions::LocalAddresses::of(&program.funcs[fi]);
                    let local = |f: &vir::Function, b| held.appended(f, b);
                    inline::run_helpers_where(program, fi, &appends, &bodies, local);
                }
                let aggs = &program.aggs;
                let funcs = (program.funcs.iter_mut().zip(&calling)).filter(|(_, c)| **c);
                each_function(funcs.map(|(f, _)| f), t, |t, func| {
                    // As a speed round does, until the arrays' addresses are gone.
                    for _ in 0..MAX_ROUNDS {
                        let mut changed = t.time("copyprop", || copyprop::run(func));
                        changed |= t.time("addr_forward", || addr_forward::run(aggs, func));
                        changed |= t.time("sroa", || sroa::run(aggs, func));
                        changed |= t.time("dce", || dce::run(aggs, func));
                        changed |= t.time("simplify_cfg", || simplify_cfg::run(func));
                        if !changed {
                            break;
                        }
                    }
                    false
                });
            }
            // Functions left that return an object they make: callers that only read its parts.
            let optimizes = |f: &vir::Function| served.optimizes(f);
            let parts = t.time("box_parts", || box_parts::copies(program, optimizes));
            let changing = heap_sroa::changing(program);
            if let Some(allocator) = heap_sroa::Allocator::find(program, &changing)
                .filter(|_| parts.iter().any(Option::is_some))
            {
                let aggs = &program.aggs;
                each_function(served.bodies(&mut program.funcs), t, |t, func| {
                    if t.time("box_parts", || {
                        box_parts::run(aggs, allocator, &parts, func)
                    }) {
                        t.time("sroa", || sroa::run(aggs, func));
                        t.time("copyprop", || copyprop::run(func));
                        t.time("dce", || dce::run(aggs, func));
                        t.time("simplify_cfg", || simplify_cfg::run(func));
                    }
                    false
                });
            }
            // The objects whose appends are calls until here, and those only dead copies tie to an
            // escaping pointer (#4172).
            let allocator = heap_sroa::Allocator::find(program, &changing);
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("heap_sroa", || heap_sroa::run_late(aggs, allocator, func)) {
                    t.time("sroa", || sroa::run(aggs, func));
                    t.time("copyprop", || copyprop::run(func));
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            let paired = t.time("fits_pair", || fits_pair::run(program));
            for f in paired {
                let func = &mut program.funcs[f];
                if !served.optimizes(func) {
                    continue;
                }
                t.time("simplify_cfg", || simplify_cfg::run(func));
                t.time("dce", || dce::run(&program.aggs, func));
            }
            let borrowed = t.time("borrowed_copies", || {
                borrowed_copies::counted::run(program, disposes)
            });
            let changed = (program.funcs.iter_mut().zip(borrowed)).filter(|(_, b)| *b);
            for (func, _) in changed.filter(|(f, _)| served.optimizes(f)) {
                // The releases' tests now branch to one block either way.
                t.time("simplify_cfg", || simplify_cfg::run(func));
                t.time("copyprop", || copyprop::run(func));
                t.time("dce", || dce::run(&program.aggs, func));
                t.time("simplify_cfg", || simplify_cfg::run(func));
            }
            let allocator = heap_sroa::Allocator::find(program, &changing);
            let probes = map_probe::Probes::find(program);
            let lookups = module_state::Lookups::find(program);
            // The read-only summaries of every function (`borrowed_copies/read_only.rs`).
            let runtime = t.time("read_only", || borrowed_copies::Runtime::find(program));
            let env = numrep::Env::of(
                &program.externs,
                &program.funcs,
                &program.aggs,
                &program.statics,
            );
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("module_state", || module_state::run(&lookups, func)) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                if t.time("map_probe", || map_probe::run(aggs, &probes, func)) {
                    t.time("copyprop", || copyprop::run(func));
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                if t.time("borrowed_copies", || {
                    borrowed_copies::run(aggs, &runtime, func)
                }) {
                    t.time("copyprop", || copyprop::run(func));
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                if t.time("string_views", || {
                    borrowed_copies::run_views(aggs, &runtime, func)
                }) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                if t.time("numrep", || numrep::run(&env, func)) {
                    numrep_cleanup(aggs, func, t);
                }
                t.time("numrep", || numrep::step_counter::run(func));
                t.time("divisions", || divisions::run(func));
                t.time("dead_fills", || dead_fills::run(aggs, allocator, func));
                if t.time("dropped_zeros", || dropped_zeros::run(&runtime, func)) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            promote_memory(program, served, t);
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("whole_copies", || whole_copies::run(aggs, func)) {
                    t.time("dce", || dce::run(aggs, func));
                }
                false
            });
            // A loop's `charCodeAt` of text that is not ASCII steps a cursor (`char_cursor`).
            if let Some(cursor) = char_cursor::Cursor::find(program) {
                let aggs = &program.aggs;
                each_function(served.bodies(&mut program.funcs), t, |t, func| {
                    if t.time("char_cursor", || char_cursor::run(aggs, &cursor, func)) {
                        t.time("simplify_cfg", || simplify_cfg::run(func));
                    }
                    false
                });
            }
            let kinds = invariant_reads::Kinds::of(&program.aggs, &program.externs)
                .with_appends(append_versions::appends(&program.funcs));
            let keeps = frozen_tests::mark_keeping(program);
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("invariant_reads", || {
                    invariant_reads::run(aggs, &kinds, func)
                }) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                if t.time("frozen_tests", || frozen_tests::run(&keeps, func)) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            // Every program: a loop's range tests are comparisons too (an element's check,
            // `f32x8.fits`), not only `fits` externs.
            let externs = range_versions::Externs::of(&program.externs);
            // The cleanup folds the copies' decided tests (`true`): their branches and panic
            // paths go. Calls were devirtualized by the rounds before, so it needs no signatures.
            let fold = constfold::Program::of(&[]);
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("range_versions", || {
                    range_versions::run(aggs, &externs, func)
                }) {
                    t.time("constfold", || constfold::run(&fold, func));
                    t.time("copyprop", || copyprop::run(func));
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            let aggs = &program.aggs;
            each_function(served.bodies(&mut program.funcs), t, |t, func| {
                if t.time("check_spans", || check_spans::run(aggs, func)) {
                    t.time("copyprop", || copyprop::run(func));
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            // The table of a switch that only gives constants, once no pass reads them any more.
            let mut tables = switch_tables::Tables::default();
            for func in served.bodies(&mut program.funcs) {
                let statics = &mut program.statics;
                if t.time("switch_tables", || {
                    switch_tables::run(func, statics, &mut tables)
                }) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
            }
            let no_return = cold_calls::NoReturn::find(program);
            let fill = thrown_exits::hook(program);
            let aggs = &program.aggs;
            let funcs = program.funcs.iter_mut().filter(|f| served.optimizes(f));
            each_function(funcs, t, |t, func| {
                if t.time("cold_calls", || cold_calls::run(&no_return, func)) {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                // Before the ways out are shared: a call whose error is only passed on needs none.
                if t.time("return_slots", || return_slots::run(aggs, func)) {
                    t.time("dce", || dce::run(aggs, func));
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                    if t.time("return_slots", || return_slots::join_returns(func)) {
                        t.time("dce", || dce::run(aggs, func));
                        t.time("simplify_cfg", || simplify_cfg::run(func));
                    }
                }
                if fill.is_some_and(|f| t.time("thrown_exits", || thrown_exits::run(aggs, f, func)))
                {
                    t.time("simplify_cfg", || simplify_cfg::run(func));
                }
                false
            });
            t.time("null_exits", || null_exits::run(program));
            t.time("shared_exits", || shared_exits::run(program));
            t.time("cast_exits", || cast_exits::run(program));
            t.time("heap_calls", || heap_calls::run(program, true));
        }
    }
    let speed = matches!(level, OptLevel::Speed);
    // Call-site hints stand for one call site (`inline::hints`); `settle` ran at `Speed` only.
    t.time("inline_hints", || inline::hints::check(program, speed));
    t.time("dead_funcs", || dead_funcs::run(program));
    // The passes built lists again one entry at a time, after lowering trimmed them.
    each_function(with_bodies(&mut program.funcs), t, |t, func| {
        t.time("trim", || func.trim());
        false
    });
}

/// `work` on each of `funcs`, on several threads when there are enough functions (`parallel`):
/// a per-function pass reads the rest of the program only, so each function sees the same inputs
/// whatever the number of threads. A pass's time is the sum over the threads. Whether `work`
/// changed any function.
fn each_function<'f>(
    funcs: impl Iterator<Item = &'f mut vir::Function>,
    t: &mut PassTimings,
    work: impl Fn(&mut PassTimings, &mut vir::Function) -> bool + Sync,
) -> bool {
    let mut funcs: Vec<&mut vir::Function> = funcs.collect();
    let per_thread = parallel::for_each(
        &mut funcs,
        || (PassTimings::new(), false),
        |(t, changed), func| {
            *changed |= velt_common::ice::noting(
                func,
                |f| work(t, f),
                |f| velt_vir::working_on("optimizing", f),
            );
        },
    );
    let mut changed = false;
    for (thread, c) in &per_thread {
        t.add(thread);
        changed |= c;
    }
    changed
}

/// After `numrep` changed `func`: forward the copies it made, fold what that exposed (an
/// integer compared with itself), and drop what became dead.
pub(crate) fn numrep_cleanup(
    aggs: &[vir::AggLayout],
    func: &mut vir::Function,
    t: &mut PassTimings,
) {
    t.time("copyprop", || copyprop::run(func));
    if t.time("numrep", || numrep::self_comparisons(func)) {
        t.time("simplify_cfg", || simplify_cfg::run(func));
    }
    t.time("dce", || dce::run(aggs, func));
}

/// Promote `noalias` and `frozen` pointees and async frame slots (after inlining settled which
/// bodies they live in), then clean up the loads and stores it moved.
fn promote_memory(program: &mut vir::Program, served: Served, t: &mut PassTimings) {
    let signatures = t.time("signatures", || callgraph::signatures(program));
    let fold = constfold::Program::of(&signatures);
    let aggs = &program.aggs;
    // A program with cleanup pads (it catches) keeps promoted memory current on unwind edges.
    let resume = (program.externs.iter())
        .position(|e| velt_vir::eh::is_resume(&e.symbol))
        .map(|i| vir::ExternId(i as u32));
    each_function(served.bodies(&mut program.funcs), t, |t, func| {
        let mut changed = t.time("noalias", || noalias::run(aggs, func, resume));
        changed |= t.time("frozen", || frozen::run(aggs, func));
        changed |= t.time("frame_slots", || frame_slots::run(aggs, func, resume));
        if changed {
            t.time("constfold", || constfold::run(&fold, func));
            t.time("copyprop", || copyprop::run(func));
            t.time("dce", || dce::run(aggs, func));
            t.time("simplify_cfg", || simplify_cfg::run(func));
        }
        false
    });
}

/// What one round of the `Speed` pipeline did.
struct Round {
    changed: bool,
    /// `heap_sroa` made vtables known, and so calls direct that are not inlined yet.
    vtables: bool,
}

/// One round of the `Speed` pipeline.
fn speed_round(
    program: &mut vir::Program,
    budget: &mut inline::Budget,
    specs: &mut const_fields::Specializations,
    served: Served,
    t: &mut PassTimings,
) -> Round {
    let mut changed = t.time("inline", || inline::run(program, budget, served));
    changed |= t.time("const_fields", || const_fields::run(program, specs));
    let signatures = t.time("signatures", || callgraph::signatures(program));
    let fold = constfold::Program::of(&signatures);
    let changing = heap_sroa::changing(program);
    let allocator = heap_sroa::Allocator::find(program, &changing);
    // A function inlining left without callers (one called once, now in its caller) is removed
    // at the end: optimizing it again would only double the work on its body.
    let live = t.time("dead_funcs", || dead_funcs::live_functions(program));
    let funcs = (program.funcs.iter_mut().zip(live))
        .filter(|(f, l)| *l && !f.blocks.is_empty() && served.optimizes(f));
    let (aggs, statics) = (&program.aggs, &program.statics);
    let vtables = std::sync::atomic::AtomicBool::new(false);
    // Per function whose objects' vtables became known, the callees its calls through them now
    // name directly: the next round inlines them whatever is left of the budget (`inline`).
    let made_direct = std::sync::Mutex::new(Vec::<(String, Vec<vir::FuncId>)>::new());
    changed |= each_function(funcs.map(|(f, _)| f), t, |t, func| {
        let mut changed = t.time("vtable_loads", || {
            vtable_loads::run(aggs, statics, allocator, func)
        });
        changed |= t.time("fresh_words", || fresh_words::run(aggs, allocator, func));
        changed |= t.time("constfold", || constfold::run(&fold, func));
        changed |= t.time("copyprop", || copyprop::run(func));
        changed |= t.time("struct_slots", || struct_slots::run(aggs, func));
        changed |= t.time("addr_forward", || addr_forward::run(aggs, func));
        let sroa = t.time("heap_sroa", || heap_sroa::run(aggs, allocator, func));
        if sroa.vtables {
            vtables.store(true, std::sync::atomic::Ordering::Relaxed);
            // Their calls direct in this round, for the next one to inline.
            let mut before: Vec<vir::FuncId> = callgraph::direct_calls(func).collect();
            before.sort_unstable();
            t.time("vtable_loads", || {
                vtable_loads::run(aggs, statics, allocator, func)
            });
            t.time("constfold", || constfold::run(&fold, func));
            let mut direct: Vec<vir::FuncId> = (callgraph::direct_calls(func))
                .filter(|c| before.binary_search(c).is_err())
                .collect();
            direct.sort_unstable();
            direct.dedup();
            if !direct.is_empty() {
                let mut made = made_direct.lock().unwrap_or_else(|e| e.into_inner());
                made.push((func.symbol.clone(), direct));
            }
        }
        changed |= sroa.any();
        changed |= t.time("enum_sroa", || enum_sroa::run(aggs, func));
        changed |= t.time("sroa", || sroa::run(aggs, func));
        changed |= t.time("dce", || dce::run(aggs, func));
        changed |= t.time("thread_tags", || thread_tags::run(aggs, func));
        changed |= t.time("decided_tests", || decided_tests::run(func));
        changed |= t.time("simplify_cfg", || simplify_cfg::run(func));
        changed
    });
    let made_direct = made_direct.into_inner().unwrap_or_else(|e| e.into_inner());
    if !made_direct.is_empty() {
        let by_symbol: rustc_hash::FxHashMap<&str, vir::FuncId> = (program.funcs.iter())
            .enumerate()
            .map(|(i, f)| (f.symbol.as_str(), vir::FuncId(i as u32)))
            .collect();
        for (symbol, callees) in made_direct {
            if let Some(&caller) = by_symbol.get(symbol.as_str()) {
                budget.made_direct.insert(caller, callees);
            }
        }
    }
    Round {
        changed,
        vtables: vtables.into_inner(),
    }
}
