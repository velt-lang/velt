//! The release pipeline (`OptLevel::Speed`): the passes in their order, over the whole program.

use velt_vir::vir;

use crate::*;

/// The `Speed` pipeline over `program`, leaving the bodies of `served` to the inliner alone.
/// Returns the inline regime the optimized-VIR cache keys library code under
/// (`inline::Budget::own_allowances`), `None` when it can key nothing.
pub(crate) fn run(program: &mut vir::Program, served: Served, t: &mut PassTimings) -> Option<bool> {
    // The facts of parameters every call sets to a constant, of the lowered program, as the
    // cache's keys hold them: `numrep` reads these, not the facts of the calls left after
    // `dead_funcs` or after inlining, which follow code outside a function's group (#2943).
    // A function the optimizer makes has none.
    let params = numrep::params::of(&program.funcs, &program.statics);
    if std::env::var_os("VELT_OPT_KEYS_DUMP").is_some() {
        cache::keys::dump(program, &params);
    }
    // The called-once rule's counts, as the cache's keys hold them (`inline::budget::Lowered`).
    let lowered = inline::Lowered::of(program);
    t.time("dead_funcs", || dead_funcs::run(program));
    t.time("gated_clones", || gated_clones::run(program));
    // Once before inlining as well: an array is still one value there, whose length
    // bounds the index loops over it (`numrep` knows a length is below 2^53); after
    // inlining, `sroa` splits it into locals the length fact no longer reaches.
    let env = numrep::Env::with_params(
        &program.externs,
        &program.funcs,
        &program.aggs,
        params.clone(),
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
    let mut budget = inline::Budget::for_program(program).with_lowered(lowered);
    let mut specs = const_fields::Specializations::default();
    for round in 0..MAX_ROUNDS {
        let done = speed_round(program, &mut budget, &mut specs, served, t);
        if !done.changed {
            break;
        }
        // Calls the last round made direct through known vtables (`heap_sroa::devirt`)
        // get one more round, to be inlined and their objects replaced: their callers and the
        // functions that reach those through calls only (`made_direct_callers`).
        // Whether some function's vtables became known is a fact of the whole program; with
        // the round over every function, one still changing got it in one program and not in
        // another with the same code for it (#2943).
        if round + 1 == MAX_ROUNDS && !budget.made_direct.is_empty() {
            budget.only = Some(made_direct_callers(program, &budget.made_direct));
            speed_round(program, &mut budget, &mut specs, served, t);
            budget.only = None;
        }
    }
    // Carried call-site hints stand for one join each (`inline::hints`), settled while the
    // inliner's record of where they came from still names these functions.
    t.time("inline_hints", || budget.settle_hints(program));
    // What inlining left without callers, before the passes below go over every function.
    t.time("dead_funcs", || dead_funcs::run(program));
    // The loops around appends, once inlining has put them there, copied (module doc).
    let appends = append_versions::appends(&program.funcs);
    let kinds =
        invariant_reads::Kinds::of(&program.aggs, &program.externs).with_appends(appends.clone());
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
    let calling = append_versions::callers(&appends, &program.funcs, served);
    if calling.contains(&true) {
        let bodies = append_versions::bodies(&appends, &program.funcs);
        for (fi, _) in calling.iter().enumerate().filter(|(_, c)| **c) {
            append_versions::fresh_addresses(&appends, &mut program.funcs[fi]);
            let local = append_versions::of_local;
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
    // The objects whose appends are calls until here, and those only dead copies tie to an
    // escaping pointer (#4172).
    let allocator = heap_sroa::Allocator::find(program);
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
    let borrowed = t.time("borrowed_copies", || borrowed_copies::counted::run(program));
    let changed = (program.funcs.iter_mut().zip(borrowed)).filter(|(_, b)| *b);
    for (func, _) in changed.filter(|(f, _)| served.optimizes(f)) {
        // The releases' tests now branch to one block either way.
        t.time("simplify_cfg", || simplify_cfg::run(func));
        t.time("copyprop", || copyprop::run(func));
        t.time("dce", || dce::run(&program.aggs, func));
        t.time("simplify_cfg", || simplify_cfg::run(func));
    }
    let allocator = heap_sroa::Allocator::find(program);
    let probes = map_probe::Probes::find(program);
    let lookups = module_state::Lookups::find(program);
    // The read-only summaries of every function (`borrowed_copies/read_only.rs`).
    let runtime = t.time("read_only", || borrowed_copies::Runtime::find(program));
    let env = numrep::Env::with_params(
        &program.externs,
        &program.funcs,
        &program.aggs,
        params.clone(),
    );
    let aggs = &program.aggs;
    each_function(served.bodies(&mut program.funcs), t, |t, func| {
        if t.time("module_state", || module_state::run(lookups, func)) {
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
    let no_return = cold_calls::NoReturn::find(program);
    let funcs = program.funcs.iter_mut().filter(|f| served.optimizes(f));
    each_function(funcs, t, |t, func| {
        if t.time("cold_calls", || cold_calls::run(&no_return, func)) {
            t.time("simplify_cfg", || simplify_cfg::run(func));
        }
        false
    });
    budget.own_allowances()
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

/// The functions of the round for calls made direct: the callers in `made_direct` and every
/// function that reaches one of them through direct calls. Which ones a function reaches depends
/// on its callees only, as the optimized-VIR cache's group keys do (#2943).
fn made_direct_callers(
    program: &vir::Program,
    made_direct: &rustc_hash::FxHashMap<vir::FuncId, Vec<vir::FuncId>>,
) -> rustc_hash::FxHashSet<vir::FuncId> {
    let n = program.funcs.len();
    let mut callers: Vec<Vec<usize>> = vec![vec![]; n];
    for (i, f) in program.funcs.iter().enumerate() {
        for c in callgraph::direct_calls(f).filter(|c| (c.0 as usize) < n) {
            callers[c.0 as usize].push(i);
        }
    }
    let mut seen: rustc_hash::FxHashSet<vir::FuncId> = made_direct.keys().copied().collect();
    let mut work: Vec<usize> = seen.iter().map(|f| f.0 as usize).collect();
    while let Some(f) = work.pop() {
        for &c in callers.get(f).into_iter().flatten() {
            if seen.insert(vir::FuncId(c as u32)) {
                work.push(c);
            }
        }
    }
    seen
}

/// What one round of the `Speed` pipeline did.
struct Round {
    changed: bool,
}

/// One round of the `Speed` pipeline.
fn speed_round(
    program: &mut vir::Program,
    budget: &mut inline::Budget,
    specs: &mut const_fields::Specializations,
    served: Served,
    t: &mut PassTimings,
) -> Round {
    // The round for calls made direct only: their callers (`inline::Budget::only`).
    let only = budget.only.clone();
    let mut changed = t.time("inline", || inline::run(program, budget, served));
    if only.is_none() {
        changed |= t.time("const_fields", || const_fields::run(program, specs));
    }
    let signatures = t.time("signatures", || callgraph::signatures(program));
    let fold = constfold::Program::of(&signatures);
    let allocator = heap_sroa::Allocator::find(program);
    // A function inlining left without callers (one called once, now in its caller) is removed
    // at the end: optimizing it again would only double the work on its body.
    let live = t.time("dead_funcs", || dead_funcs::live_functions(program));
    let funcs = (program.funcs.iter_mut().zip(live).enumerate())
        .filter(|(i, _)| (only.as_ref()).is_none_or(|o| o.contains(&vir::FuncId(*i as u32))))
        .map(|(_, f)| f)
        .filter(|(f, l)| *l && !f.blocks.is_empty() && served.optimizes(f));
    let (aggs, statics) = (&program.aggs, &program.statics);
    // Per function whose objects' vtables became known, the callees its calls through them now
    // name directly: the next round inlines them whatever is left of the budget (`inline`).
    let made_direct = std::sync::Mutex::new(Vec::<(String, Vec<vir::FuncId>)>::new());
    changed |= each_function(funcs.map(|(f, _)| f), t, |t, func| {
        let mut changed = t.time("vtable_loads", || {
            vtable_loads::run(aggs, statics, allocator, func)
        });
        changed |= t.time("constfold", || constfold::run(&fold, func));
        changed |= t.time("copyprop", || copyprop::run(func));
        changed |= t.time("addr_forward", || addr_forward::run(aggs, func));
        let sroa = t.time("heap_sroa", || heap_sroa::run(aggs, allocator, func));
        if sroa.vtables {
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
    Round { changed }
}
