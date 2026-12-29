//! Debug builds' inlining: only the compiler's small helpers and std's trivial forwarders are
//! inlined (`help`, `std_forwarders`), so user code keeps its calls and stays debuggable.

use velt_vir::vir::{AggLayout, Callee, ExternId, Function, Inline, Program, Terminator};

use super::{cost, never_returns, splice, TRIVIAL_COST};
use crate::callgraph::direct_calls;
use crate::{numrep, parallel};

/// [`help`] into function `fi` alone, the helpers' bodies from `bodies` (as they were
/// when they were lowered: `velt dev`'s kept debug pipeline, lib.rs).
pub(crate) fn run_helpers_into(
    program: &mut Program,
    fi: usize,
    helpers: &[bool],
    bodies: &rustc_hash::FxHashMap<usize, velt_vir::vir::Function>,
) {
    let original_blocks = program.funcs[fi].blocks.len();
    for bi in 0..original_blocks {
        let Terminator::Call {
            callee: Callee::Func(callee),
            args,
            ..
        } = &program.funcs[fi].blocks[bi].term
        else {
            continue;
        };
        let ci = callee.0 as usize;
        let Some(body) = bodies
            .get(&ci)
            .filter(|_| helpers.get(ci).copied().unwrap_or(false))
        else {
            continue;
        };
        if body.blocks.is_empty() || !splice::arity_matches(args, body) {
            continue;
        }
        let resume = splice::resume_extern(&program.externs);
        splice::inline_call(&program.aggs, &mut program.funcs[fi], bi, body, resume);
    }
}

/// [`run_helpers_into`], only at the calls (by block) `at` accepts.
pub(crate) fn run_helpers_where(
    program: &mut Program,
    fi: usize,
    helpers: &[bool],
    bodies: &rustc_hash::FxHashMap<usize, velt_vir::vir::Function>,
    at: impl Fn(&Function, usize) -> bool,
) {
    let original_blocks = program.funcs[fi].blocks.len();
    for bi in 0..original_blocks {
        let Terminator::Call {
            callee: Callee::Func(callee),
            args,
            ..
        } = &program.funcs[fi].blocks[bi].term
        else {
            continue;
        };
        let ci = callee.0 as usize;
        let Some(body) = bodies
            .get(&ci)
            .filter(|_| helpers.get(ci).copied().unwrap_or(false))
        else {
            continue;
        };
        if body.blocks.is_empty()
            || !splice::arity_matches(args, body)
            || !at(&program.funcs[fi], bi)
        {
            continue;
        }
        let resume = splice::resume_extern(&program.externs);
        splice::inline_call(&program.aggs, &mut program.funcs[fi], bi, body, resume);
    }
}

/// Add to `helpers` (debug builds, [`help`]) the standard library's trivial functions
/// (cost at most `TRIVIAL_COST`: a forwarder such as `appendJsonString(out, s)` or a builder's
/// one-call method, and the forwarders generated code for std writes): each is a function the
/// backend would compile, for a call that stepping through user code never enters. Those that
/// call a helper stay functions (helpers do not call each other), and so do std/lang's (the
/// compiler's hooks and the language's runtime code).
pub(crate) fn std_forwarders(funcs: &[Function], helpers: &mut [bool]) {
    let candidate: Vec<bool> = (funcs.iter().zip(&*helpers))
        .map(|(f, &helper)| !helper && may_forward(f))
        .collect();
    for (i, f) in funcs.iter().enumerate() {
        let calls_helper = direct_calls(f).any(|c| {
            let c = c.0 as usize;
            c == i || candidate.get(c) == Some(&true) || helpers.get(c) == Some(&true)
        });
        if candidate[i] && !calls_helper {
            helpers[i] = true;
        }
    }
}

/// What [`help`] learns of a program.
pub(crate) struct Helped {
    /// The helpers ([`crate::debug_inlined`]).
    pub helpers: Vec<bool>,
    /// Their bodies.
    pub bodies: rustc_hash::FxHashMap<usize, Function>,
    /// Each function's part of the parameter facts, once the helpers are inlined.
    pub calls: Vec<numrep::params::Calls>,
}

/// Inlines every direct call of the compiler's small helpers and std's forwarders
/// ([`crate::debug_inlined`]; debug builds alone, so user code keeps its calls and stays debuggable;
/// helpers do not call each other): on every core, a function whose body is put away having it only
/// while its turn lasts. The helpers' bodies stay out.
pub(crate) fn help(program: &mut Program) -> Helped {
    let int32 = numrep::int32_helpers(&program.funcs);
    let mut funcs: Vec<(&mut Function, bool)> = (program.funcs.iter_mut().zip(int32))
        .filter(|(f, _)| f.is_packed())
        .map(|(f, int32)| {
            let named = int32 || super::is_append(f);
            (f, named)
        })
        .filter(|(f, named)| *named || of_std(f))
        .collect();
    parallel::for_each(
        &mut funcs,
        || (),
        |(), (f, named)| {
            if *named || may_forward(&f.whole()) {
                f.unpack();
            }
        },
    );
    let helpers = crate::debug_inlined(&program.funcs);
    let bodies: rustc_hash::FxHashMap<usize, Function> = (helpers.iter().enumerate())
        .filter(|(_, h)| **h)
        .map(|(i, _)| (i, program.funcs[i].clone()))
        .collect();
    let mut calls: Vec<numrep::params::Calls> = Vec::new();
    calls.resize_with(program.funcs.len(), Default::default);
    let resume = splice::resume_extern(&program.externs);
    let aggs = &program.aggs;
    let mut funcs: Vec<_> = program
        .funcs
        .iter_mut()
        .zip(&mut calls)
        .enumerate()
        .collect();
    parallel::for_each(
        &mut funcs,
        || (),
        |(), (i, (f, calls))| {
            f.with_body_read(|f| {
                let inlined = !helpers[*i] && inline_into(aggs, f, resume, &bodies);
                **calls = numrep::params::calls_of(f);
                inlined
            });
        },
    );
    Helped {
        helpers,
        bodies,
        calls,
    }
}

/// Inlines the direct calls of the functions `bodies` has into `func`. Whether there were any.
fn inline_into(
    aggs: &[AggLayout],
    func: &mut Function,
    resume: Option<ExternId>,
    bodies: &rustc_hash::FxHashMap<usize, Function>,
) -> bool {
    let mut any = false;
    for bi in 0..func.blocks.len() {
        let Terminator::Call {
            callee: Callee::Func(callee),
            args,
            ..
        } = &func.blocks[bi].term
        else {
            continue;
        };
        let body = bodies.get(&(callee.0 as usize));
        if let Some(body) = body.filter(|b| !b.blocks.is_empty() && splice::arity_matches(args, b))
        {
            splice::inline_call(aggs, func, bi, body, resume);
            any = true;
        }
    }
    any
}

/// Is function `i` of `funcs` one [`std_forwarders`] adds to `helpers`? It looks at the function and
/// at those it calls alone. `helper`: is a function one of them already?
pub(crate) fn is_std_forwarder(
    funcs: &[Function],
    i: usize,
    helper: impl Fn(usize) -> bool,
) -> bool {
    let calls_helper = |c: velt_vir::vir::FuncId| {
        let c = c.0 as usize;
        // One that calls none itself becomes one, and one that does stays a call: no difference
        // here, as either makes the caller no forwarder.
        c == i || helper(c) || funcs.get(c).is_some_and(may_forward)
    };
    !helper(i) && may_forward(&funcs[i]) && !direct_calls(&funcs[i]).any(calls_helper)
}

/// May `f` be a [`std_forwarders`] helper, by its name?
fn of_std(f: &Function) -> bool {
    // Not std/lang: the compiler's hooks and the language's runtime code, whose calls
    // stay visible in a debug build's code. Except the helpers of the code generated
    // for `deepEqual` and `toEqual` (std/lang/equal), which only that code calls.
    let lang = f.symbol.starts_with("_V3stdP4lang") && !f.symbol.starts_with(STD_EQUAL);
    (f.symbol.starts_with("_V3std") && !lang) || f.symbol.starts_with(GENERATED_STD)
}

/// May `f` be a [`std_forwarders`] helper, by itself?
fn may_forward(f: &Function) -> bool {
    of_std(f)
                && !f.blocks.is_empty()
                // Exported too: the std cache's objects may call it (its body stays).
                && f.linkage != velt_vir::vir::Linkage::Import
                && !never_returns(f)
                && f.target.is_empty()
                && f.inline != Inline::Never
                && cost(f) <= TRIVIAL_COST
}

/// The symbol prefix of std/lang/equal: `generated.velt`'s helpers (`identity`, `beginPair`, …).
const STD_EQUAL: &str = "_V3stdP4langP5equal";

/// The symbol prefix of the code generated for std's generated functions
/// (`<generated>/std/…`, velt_sema `generated`).
pub(super) const GENERATED_STD: &str = "_V15_3cgenerated_3eP3std";
