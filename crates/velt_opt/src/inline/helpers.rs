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
    /// Of each function: was it left put away, so not verified? It calls no helper, and its calls
    /// were noted ([`velt_vir::vir::CallNotes`]).
    pub left: Vec<bool>,
}

/// Inlines every direct call of the compiler's small helpers and std's forwarders
/// ([`crate::debug_inlined`]; debug builds alone, so user code keeps its calls and stays debuggable;
/// helpers do not call each other): on every core, a function whose body is put away having it only
/// while its turn lasts. The helpers' bodies stay out. With `check` each function is verified first
/// ([`velt_vir::verify_function`]), in the same turn: the errors, in the functions' order. (But for
/// those it leaves put away, [`Helped::left`].)
pub(crate) fn help(program: &mut Program, check: bool) -> Result<Helped, Vec<String>> {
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
            if *named || (may_forward_by_head(f) && may_forward(&f.whole())) {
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
    let inline = |i: usize, f: &mut Function, calls: &mut numrep::params::Calls| {
        let inlined = !helpers[i] && inline_into(&program.aggs, f, resume, &bodies);
        *calls = numrep::params::calls_of(f);
        inlined
    };
    // Most call no helper, and what their calls pass was noted when they were put away.
    let mut left = vec![false; program.funcs.len()];
    for (i, f) in program.funcs.iter().enumerate() {
        let is_helper = |c: velt_vir::vir::FuncId| helpers.get(c.0 as usize) == Some(&true);
        if let Some(notes) = f.packed.calls() {
            if !notes.calls.iter().any(|&(c, _)| is_helper(c)) {
                (calls[i], left[i]) = (numrep::params::Calls::noted(notes), true);
            }
        }
    }
    // A check reads the declarations of the whole program: what a function whose body was put away
    // becomes stands beside it until all are checked, and one whose body is out is changed then.
    let mut funcs: Vec<(usize, Option<Function>, &mut numrep::params::Calls)> =
        (calls.iter_mut().enumerate())
            .filter(|(i, _)| !left[*i])
            .map(|(i, calls)| (i, None, calls))
            .collect();
    let wrong = parallel::for_each(&mut funcs, Vec::new, |wrong, (i, new, calls)| {
        let f = &program.funcs[*i];
        let whole = f.whole();
        if check {
            let id = velt_vir::vir::FuncId(*i as u32);
            if let Err(errs) = velt_vir::verify_function(program, id, &whole) {
                return wrong.push((*i, errs));
            }
        }
        if let std::borrow::Cow::Owned(mut whole) = whole {
            if inline(*i, &mut whole, calls) {
                whole.pack();
                *new = Some(whole);
            }
        }
    });
    let mut wrong: Vec<(usize, Vec<String>)> = wrong.into_iter().flatten().collect();
    if !wrong.is_empty() {
        wrong.sort_by_key(|(i, _)| *i);
        return Err(wrong.into_iter().flat_map(|(_, errs)| errs).collect());
    }
    let new: Vec<(usize, Function)> = (funcs.into_iter())
        .filter_map(|(i, new, _)| Some((i, new?)))
        .collect();
    let aggs = &program.aggs;
    let mut out: Vec<_> = (program.funcs.iter_mut().zip(&mut calls).enumerate())
        .filter(|(_, (f, _))| !f.is_packed())
        .collect();
    parallel::for_each(
        &mut out,
        || (),
        |(), (i, (f, calls))| {
            if !helpers[*i] {
                inline_into(aggs, f, resume, &bodies);
            }
            **calls = numrep::params::calls_of(f);
        },
    );
    for (i, f) in new {
        program.funcs[i] = f;
    }
    Ok(Helped {
        helpers,
        bodies,
        calls,
        left,
    })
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
    may_forward_by_head(f) && !f.blocks.is_empty() && !never_returns(f) && cost(f) <= TRIVIAL_COST
}

/// The part of [`may_forward`] a function whose body is put away tells too: most of std's functions
/// aren't unpacked for the rest.
fn may_forward_by_head(f: &Function) -> bool {
    of_std(f)
        // Exported too: the std cache's objects may call it (its body stays).
        && f.linkage != velt_vir::vir::Linkage::Import
        && f.target.is_empty()
        && f.inline != Inline::Never
        // Each costs one at least.
        && f.block_count() as u64 <= TRIVIAL_COST
}

/// The symbol prefix of std/lang/equal: `generated.velt`'s helpers (`identity`, `beginPair`, …).
const STD_EQUAL: &str = "_V3stdP4langP5equal";

/// The symbol prefix of the code generated for std's generated functions
/// (`<generated>/std/…`, velt_sema `generated`).
pub(super) const GENERATED_STD: &str = "_V15_3cgenerated_3eP3std";
