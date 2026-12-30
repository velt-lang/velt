//! The debug pipeline ([`OptLevel::None`](crate::OptLevel::None)) a function at a time: what a pass
//! needs of the whole program is found out first ([`DebugPlan::new`]), and then each function goes
//! through all passes by itself, on any thread and in any order ([`DebugPlan::run`]).

use velt_vir::vir::{AggLayout, Callee, ExternFn, FuncId, Function, Inline, Program, Terminator};

use crate::{heap_calls, inline, numrep, numrep_cleanup, parallel, simplify_cfg, PassTimings};

/// What the passes over one function read of the others.
pub struct DebugPlan {
    env: numrep::Env<'static>,
    heap: heap_calls::Plan,
    /// The functions [`DebugPlan::new`] has done, as it needed them whole.
    done: Vec<bool>,
}

/// What [`DebugPlan::asked`] found for one function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// It has been through the passes already.
    pub done: bool,
    /// What every call of it passes, where that is known.
    pub facts: String,
    /// The functions its calls may turn into calls of, those the program has: its code depends on
    /// them and their declarations. Which call turns into which goes by their symbols.
    pub makes: Vec<FuncId>,
}

impl DebugPlan {
    /// The plan for `program`. The compiler's helpers are inlined here, std's heap hooks and the
    /// functions they inline go through the passes, and the wrappers the hooks need are added.
    pub fn new(program: &mut Program, t: &mut PassTimings) -> DebugPlan {
        let calls = (t.time("inline", || inline::help(program, false)))
            .unwrap_or_else(|_| unreachable!("ICE: nothing was checked"))
            .calls;
        let params = numrep::params::merge(&program.funcs, &program.statics, &calls);
        let env = numrep::Env::with_params(
            &program.externs,
            &program.funcs,
            &program.aggs,
            params.into(),
        );
        let env = env.owned();
        let before = program.funcs.len();
        let heap = heap_calls::Plan::new(program);
        let mut plan = DebugPlan {
            env,
            heap,
            done: vec![false; program.funcs.len()],
        };
        for i in with_inlined(program, plan.heap.flattened()) {
            if i < before {
                plan.run_now(program, FuncId(i as u32), t);
            }
            plan.done[i] = true;
        }
        t.time("heap_calls", || plan.heap.flatten(program));
        plan
    }

    /// The passes over `func`, function `id` of the program with `externs` and `aggs`.
    pub fn run(
        &self,
        externs: &[ExternFn],
        aggs: &[AggLayout],
        id: FuncId,
        func: &mut Function,
        t: &mut PassTimings,
    ) {
        func.unpack();
        if func.blocks.is_empty() || self.done.get(id.0 as usize) == Some(&true) {
            return;
        }
        t.time("simplify_cfg", || simplify_cfg::run(func));
        if t.time("numrep", || numrep::run(&self.env, func)) {
            numrep_cleanup(aggs, func, t);
        }
        t.time("heap_calls", || self.heap.run(id, func, externs));
    }

    /// What [`DebugPlan::run`] goes by for `func` (function `id` as it is given to it) besides
    /// `func` itself and the declarations it names: what the rest of the program says of it. The
    /// same answers and the same function make the same code.
    pub fn asked(&self, id: FuncId, func: &Function) -> Asked {
        let calls = func.blocks.iter().filter_map(|b| match &b.term {
            Terminator::Call { callee, .. } => Some(callee),
            _ => None,
        });
        let calls: Vec<&Callee> = calls.collect();
        let mut makes = self.env.twins(&calls);
        makes.extend(self.heap.answers(id, &calls));
        Asked {
            done: self.done.get(id.0 as usize) == Some(&true),
            facts: self.env.facts(func),
            makes,
        }
    }

    /// [`DebugPlan::run`] over function `id` in `program` now: whoever needs it whole before the
    /// others are done.
    pub fn run_now(&mut self, program: &mut Program, id: FuncId, t: &mut PassTimings) {
        let i = id.0 as usize;
        program.funcs[i].unpack();
        let (externs, aggs) = (&program.externs, &program.aggs);
        self.run(externs, aggs, id, &mut program.funcs[i], t);
        self.done[i] = true;
    }

    /// [`DebugPlan::run`] over all of `program`'s functions, on every core. A pass's time is the sum
    /// over the threads.
    pub(crate) fn run_all(&self, program: &mut Program, t: &mut PassTimings) {
        let (externs, aggs) = (&program.externs, &program.aggs);
        let mut funcs: Vec<(FuncId, &mut Function)> = (program.funcs.iter_mut().enumerate())
            .filter(|(_, f)| f.has_body())
            .map(|(i, f)| (FuncId(i as u32), f))
            .collect();
        let per_thread = parallel::for_each(&mut funcs, PassTimings::new, |t, (id, func)| {
            velt_common::ice::noting(
                func,
                |f| self.run(externs, aggs, *id, f, t),
                |f| velt_vir::working_on("optimizing", f),
            );
        });
        per_thread.iter().for_each(|thread| t.add(thread));
    }
}

/// The functions `of`, and the `@inline("always")` ones they call, and those call.
fn with_inlined(program: &Program, of: Vec<FuncId>) -> Vec<usize> {
    let mut met: Vec<usize> = of.iter().map(|f| f.0 as usize).collect();
    let mut next = 0;
    while let Some(&i) = met.get(next) {
        next += 1;
        for block in &program.funcs[i].whole().blocks {
            if let Terminator::Call {
                callee: Callee::Func(c),
                ..
            } = &block.term
            {
                let c = c.0 as usize;
                if program.funcs[c].inline == Inline::Always && !met.contains(&c) {
                    met.push(c);
                }
            }
        }
    }
    met
}
