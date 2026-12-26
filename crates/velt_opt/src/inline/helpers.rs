//! Debug builds' inlining: only the compiler's small helpers and std's trivial forwarders are
//! inlined (`run_helpers`, `std_forwarders`), so user code keeps its calls and stays debuggable.

use velt_vir::vir::{Callee, Function, Inline, Program, Terminator};

use super::{cost, never_returns, splice, TRIVIAL_COST};
use crate::callgraph::direct_calls;
use crate::KeptCalls;

/// Inline every direct call to a function marked in `helpers` (debug builds: the compiler's
/// small helpers only, so user code keeps its calls and stays debuggable). Helpers must not
/// call each other.
/// [`run_helpers`] into function `fi` alone, the helpers' bodies from `bodies` (as they were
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

/// [`run_helpers_into`] for every function that is no helper: which were inlined into which.
pub(crate) fn run_helpers(program: &mut Program, helpers: &[bool]) -> Inlined {
    let mut inlined = Inlined::default();
    for fi in 0..program.funcs.len() {
        if helpers[fi] {
            continue;
        }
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
            // A declaration (an `Import` without a body) stays a call.
            if !helpers.get(ci).copied().unwrap_or(false)
                || program.funcs[ci].blocks.is_empty()
                || !splice::arity_matches(args, &program.funcs[ci])
            {
                continue;
            }
            let body = program.funcs[ci].clone();
            let resume = splice::resume_extern(&program.externs);
            splice::inline_call(&program.aggs, &mut program.funcs[fi], bi, &body, resume);
            inlined.note(fi, ci);
        }
    }
    inlined
}

/// Which functions a debug build inlined into which, by index, in the order it did, each pair once.
#[derive(Debug, Default)]
pub(crate) struct Inlined(Vec<(usize, Vec<usize>)>);

impl Inlined {
    pub(crate) fn note(&mut self, caller: usize, callee: usize) {
        if self.0.last().is_none_or(|(c, _)| *c != caller) {
            self.0.push((caller, vec![]));
        }
        if let Some((_, callees)) = self.0.last_mut() {
            if !callees.contains(&callee) {
                callees.push(callee);
            }
        }
    }

    /// By symbol: a caller comes twice where two passes inlined into it.
    pub(crate) fn named(&self, funcs: &[Function]) -> Vec<(String, Vec<String>)> {
        let name = |i: usize| funcs[i].symbol.clone();
        (self.0.iter())
            .map(|(f, callees)| (name(*f), callees.iter().map(|&c| name(c)).collect()))
            .collect()
    }
}

/// Add to `helpers` (debug builds, [`run_helpers`]) the standard library's trivial functions
/// (cost at most `TRIVIAL_COST`: a forwarder such as `appendJsonString(out, s)` or a builder's
/// one-call method, and the forwarders generated code for std writes): each is a function the
/// backend would compile, for a call that stepping through user code never enters. Those that
/// call a helper stay functions (helpers do not call each other), and so do std/lang's (the
/// compiler's hooks and the language's runtime code).
///
/// Of a function kept from an earlier build only its stand-in is here: whether it is trivial is
/// what `kept` says. One that is stays a function, or it would not have been kept.
pub(crate) fn std_forwarders(funcs: &[Function], kept: &KeptCalls, helpers: &mut [bool]) {
    let is_kept = |f: &Function| !kept.calls.is_empty() && kept.calls.contains_key(&f.symbol);
    let candidate: Vec<bool> = (funcs.iter().enumerate())
        .map(|(i, f)| !helpers[i] && !is_kept(f) && trivial_std(f))
        .collect();
    for (i, f) in funcs.iter().enumerate() {
        let calls_helper = direct_calls(f).any(|c| {
            let c = c.0 as usize;
            c == i
                || candidate.get(c) == Some(&true)
                || helpers.get(c) == Some(&true)
                || (!kept.trivial.is_empty()
                    && funcs
                        .get(c)
                        .is_some_and(|f| kept.trivial.contains(&f.symbol)))
        });
        if candidate[i] && !calls_helper {
            helpers[i] = true;
        }
    }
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
        c == i || helper(c) || funcs.get(c).is_some_and(trivial_std)
    };
    !helper(i) && trivial_std(&funcs[i]) && !direct_calls(&funcs[i]).any(calls_helper)
}

/// Is `f` one of the standard library's trivial functions ([`std_forwarders`])?
pub fn trivial_std(f: &Function) -> bool {
    // Not std/lang: the compiler's hooks and the language's runtime code, whose calls stay visible
    // in a debug build's code. Except the helpers of the code generated for `deepEqual` and
    // `toEqual` (std/lang/equal), which only that code calls.
    let lang = f.symbol.starts_with("_V3stdP4lang") && !f.symbol.starts_with(STD_EQUAL);
    let std = (f.symbol.starts_with("_V3std") && !lang) || f.symbol.starts_with(GENERATED_STD);
    std && !f.blocks.is_empty()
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
