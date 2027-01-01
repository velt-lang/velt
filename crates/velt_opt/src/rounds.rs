//! The rounds of the `Speed` pipeline: inlining, then the passes over every function it changed.

use velt_vir::vir;

use crate::away::Away;
use crate::{
    addr_forward, callgraph, const_fields, constfold, copyprop, dce, dead_funcs, decided_tests,
    each_function, enum_sroa, fresh_words, heap_sroa, inline, simplify_cfg, sroa, struct_slots,
    thread_tags, vtable_loads, PassTimings, Served,
};

/// What one round of the `Speed` pipeline did.
pub(crate) struct Round {
    pub(crate) changed: bool,
    /// `heap_sroa` made vtables known, and so calls direct that are not inlined yet.
    pub(crate) vtables: bool,
}

/// One round of the `Speed` pipeline. `puts_away`: from the end of a function's visit by the inliner to
/// the passes over it, it is put away (`crate::away`); what no passes are for stays so to the next round.
/// `drops`: a function nothing calls any more loses its body at the end.
pub(crate) fn speed_round(
    program: &mut vir::Program,
    (budget, specs): (&mut inline::Budget, &mut const_fields::Specializations),
    served: Served,
    (puts_away, drops): (bool, bool),
    t: &mut PassTimings,
) -> Round {
    let left = program.funcs.iter_mut().filter(|f| f.is_packed());
    each_function(left, t, |t, func| {
        t.time("unpack", || func.unpack());
        false
    });
    let mut away = Away::new();
    let mut changed = t.time("inline", || {
        inline::run(program, budget, served, puts_away.then_some(&mut away))
    });
    changed |= t.time("const_fields", || {
        const_fields::run(program, specs, &mut away)
    });
    for (copy, callees) in specs.take_direct() {
        budget.made_direct.entry(copy).or_default().extend(callees);
    }
    let signatures = t.time("signatures", || callgraph::signatures(program));
    let fold = constfold::Program::of(&signatures);
    let changing = heap_sroa::changing(program);
    let allocator = heap_sroa::Allocator::find(program, &changing);
    // A function inlining left without callers (one called once, now in its caller) is removed at the
    // end, when the numbers may change: optimizing it again would only double the work on its body.
    let live = t.time("dead_funcs", || {
        dead_funcs::live_by(program, &away.refers(program))
    });
    // In a large program it loses its body now (a quarter of what the program takes): in the rounds to
    // come it takes nothing of the budget, and what it called is remembered (`Budget::note_dropped`).
    // Not in a smaller one, which needs no room: what its dead functions still do to the inliner's and
    // `const_fields`' choices is part of how fast it is (`sort` specialized for its comparison).
    if drops {
        budget.note_dropped(program, &live, &away.refers(program));
        budget.note_clones(specs.clones());
        specs.forget(&live);
        dead_funcs::drop_bodies(program, &live);
    }
    drop(away);
    if puts_away {
        t.time("put away", || crate::away::all(program));
    }
    let funcs = (program.funcs.iter_mut().zip(live)).filter(|(f, l)| *l && f.has_body());
    let (aggs, statics) = (&program.aggs, &program.statics);
    let vtables = std::sync::atomic::AtomicBool::new(false);
    // Per function whose objects' vtables became known, the callees its calls through them now
    // name directly: the next round inlines them whatever is left of the budget (`inline`).
    let made_direct = std::sync::Mutex::new(Vec::<(String, Vec<vir::FuncId>)>::new());
    changed |= each_function(funcs.map(|(f, _)| f), t, |t, func| {
        t.time("unpack", || func.unpack());
        if !served.optimizes(func) {
            return false;
        }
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
        // A local left with one assignment is followed by it at once: a closure made and called
        // here is called directly in this round, for the next one to inline.
        if t.time("dead_zeros", || crate::dead_zeros::run(func)) {
            t.time("copyprop", || copyprop::run(func));
            t.time("constfold", || constfold::run(&fold, func));
            changed = true;
        }
        changed |= t.time("thread_tags", || thread_tags::run(aggs, func));
        changed |= t.time("decided_tests", || decided_tests::run(func));
        changed |= t.time("simplify_cfg", || simplify_cfg::run(func));
        // What inlining and the passes made it grow, before the next round comes on top.
        if changed {
            t.time("trim", || func.trim());
        }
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
