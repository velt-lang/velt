//! The allocator through `declare c` (#2196): lowering's allocator calls (`velt_heap_alloc`,
//! `velt_heap_free`; rt_abi.md "Memory", which no runtime defines) become calls of std's hooks for
//! them (std/lang/hooks/heap.velt: mimalloc, wasi-libc's `malloc` on WebAssembly, with the
//! zero-size and out-of-memory checks in Velt), which the backend inlines. Lowering puts the hooks
//! in the program only when the build asks (`velt_vir::LowerOptions::heap_hooks`: every build of
//! a program, and `velt dev`'s JIT), so without them this does nothing. With std's checking allocator
//! (`LowerOptions::heap_checks`) every call of std's `endProcess` (std/lang/hooks/exit.velt, out
//! of line) becomes its `heapExit` too ([`exit_pair`]), which ends with the exit itself.
//!
//! An allocation of a size that is a constant here (objects, closure environments, counted
//! boxes) calls the hook itself, which folds to the mimalloc call and its null check. An array
//! buffer of a run-time length and array growth (`velt_heap_realloc`) call a wrapper of the hook
//! instead ([`ALLOC_WRAPPER`], [`REALLOC_WRAPPER`]): a function with the runtime function's own
//! signature that calls the hook (inlined into it) and stays out of line. velt_codegen_llvm gives
//! it the runtime function's allocator attributes (rt_abi.md "Memory"), so the loops that fill
//! or push into such a buffer see the same opaque `allockind` call as before. Both halves
//! matter (#3316, by instructions):
//! - **Inlined:** with the hook inlined at each site, LLVM compiled those loops differently (a
//!   peeled first iteration and two more induction variables in the hot path; bench/hashmap.velt
//!   +4.7% and bench/closures.velt +4.1%). With the wrapper inlinable, bench/json/parse_value.velt
//!   rose 4.2% on arm64.
//! - **Without the attributes:** an out-of-line wrapper without them cost
//!   bench/permutations.velt 3.8% on arm64 (nothing on x86-64).
//!
//! A program without the hooks (a hand-built one, as in velt_vir's own tests; every build has
//! them) keeps lowering's calls, which carry `allockind` too, and links only where something
//! defines them. An optimized one still sends every allocation that can fail through [`ALLOC_WRAPPER`], here a wrapper that calls `velt_heap_alloc`
//! itself: a size known only at run time, and a constant one above [`LARGE`] (what `heapAlloc`
//! sends out of line with the hooks). LLVM deletes an `allockind` call whose block nothing uses or
//! frees with the out-of-memory stop it would make, and the wrapper is no allocator to it
//! (tests/golden/lang/array_alloc_unused_past_memory.velt, array_alloc_runtime_exit_past_memory.velt).
//!
//! It runs last, once no pass reads the allocator calls any more (`heap_sroa`, `dead_fills`,
//! `vtable_loads`, … find them by the runtime's symbols), and until then [`dead_funcs`]
//! (crate::dead_funcs) keeps a hook alive while a live function calls its extern.
//!
//! In a debug build, where no inliner runs, the hooks and wrappers have the small functions std
//! splits them into inlined ([`flatten`]), so an allocation is one call that calls mimalloc.
//!
//! The hooks take and give addresses as `u64`, so a pointer argument is cast to `u64` before the
//! call and the result back to `ptr`: first thing in the block the call goes to when the call is
//! that block's only way in (every allocation lowering makes), else in a block of its own before
//! it.

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    BasicBlock, BlockId, Callee, Const, ExternFn, ExternId, FuncId, Function, Inline, Linkage,
    LocalDecl, Operand, Place, Program, Rvalue, Stmt, Terminator, Ty,
};

use crate::{constfold, copyprop, dce, inline, simplify_cfg};

/// Lowering's allocator externs and std's hook for each.
pub(crate) const HOOKS: [(&str, &str); 3] = [
    ("velt_heap_alloc", velt_common::std_hook!(heap_alloc)),
    ("velt_heap_realloc", velt_common::std_hook!(heap_realloc)),
    ("velt_heap_free", velt_common::std_hook!(heap_free)),
];

/// std's `endProcess` and `heapExit`, where the program has both: a build with std's checking
/// allocator lowers `heapExit` (`LowerOptions::heap_checks`), and every exit reports and checks
/// first. An object of std's functions only declares the two (veltc's `std_cache`), and its calls
/// are to go the same way as those of the program that links it.
pub(crate) fn exit_pair(program: &Program) -> Option<(FuncId, FuncId)> {
    let find = |hook: &str| {
        let symbol = velt_vir::mangle::mangle(hook);
        (program.funcs.iter())
            .position(|f| f.symbol == symbol)
            .map(|i| FuncId(i as u32))
    };
    let check = find(velt_common::std_hook!(heap_exit))?;
    Some((find(velt_common::std_hook!(process_exit))?, check))
}

/// `work` over each of the functions `of` with its body, on every core: whether it changed the
/// function, and what it says of it. The latter, in no order.
fn each_of<R: Send>(
    program: &mut Program,
    of: &[FuncId],
    work: impl Fn(FuncId, &mut Function) -> (bool, R) + Sync,
) -> Vec<R> {
    let mut wanted = vec![false; program.funcs.len()];
    of.iter().for_each(|f| wanted[f.0 as usize] = true);
    let mut funcs: Vec<(FuncId, &mut Function)> = ((0u32..).map(FuncId))
        .zip(&mut program.funcs)
        .filter(|(i, f)| wanted[i.0 as usize] && f.has_body())
        .collect();
    let said = crate::parallel::for_each(&mut funcs, Vec::new, |out, (i, f)| {
        f.with_body_read(|f| {
            let (changed, said) = work(*i, f);
            out.push(said);
            changed
        });
    });
    said.into_iter().flatten().collect()
}

/// Every call of `endProcess` in a function that isn't `heapExit` becomes a call of `heapExit`
/// ([`exit_pair`]). Whether there were any.
fn exit_calls_in(func: &mut Function, (exit, check): (FuncId, FuncId)) -> bool {
    let mut changed = false;
    for b in &mut func.blocks {
        if let Terminator::Call { callee, .. } = &mut b.term {
            if *callee == Callee::Func(exit) {
                *callee = Callee::Func(check);
                changed = true;
            }
        }
    }
    changed
}

use velt_vir::heap::{ALLOC_WRAPPER, REALLOC_WRAPPER};

/// The allocator externs `program` declares, each with the hook the program has for it.
pub(crate) fn pairs(program: &Program) -> Vec<(ExternId, FuncId)> {
    if program.externs.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for (sym, hook) in HOOKS {
        let Some(e) = program.externs.iter().position(|e| e.symbol == sym) else {
            continue;
        };
        let symbol = velt_vir::mangle::mangle(hook);
        let Some(f) = program.funcs.iter().position(|f| f.symbol == symbol) else {
            continue;
        };
        out.push((ExternId(e as u32), FuncId(f as u32)));
    }
    out
}

/// Turns every call of an allocator extern that has its hook into a call of the hook; without
/// the hooks, in an optimized program (`speed`), sends the run-time sizes through the runtime's
/// own wrapper (module docs). Whether any changed.
pub(crate) fn run(program: &mut Program, speed: bool) -> bool {
    let all: Vec<FuncId> = (0..program.funcs.len() as u32).map(FuncId).collect();
    run_in(program, speed, &all)
}

/// [`run`] where only the functions `of` may still call an allocator extern: those a reload of
/// `velt dev` changed, in a program the last run left without such calls.
pub(crate) fn run_in(program: &mut Program, speed: bool, of: &[FuncId]) -> bool {
    let turn = Turn::of(program);
    let mut said = vec![];
    if turn.exit.is_some() || !turn.pairs.is_empty() {
        let externs = std::mem::take(&mut program.externs);
        said = each_of(program, of, |i, f| {
            let said = turn.take(i, f, &externs);
            (said.changed, said)
        });
        program.externs = externs;
    }
    finish(program, speed, of, turn, said)
}

/// What becomes of the calls in one function: the first part of [`run`], for a caller that has the
/// functions' bodies out for passes of its own ([`finish`] is the rest).
pub(crate) struct Turn {
    exit: Option<(FuncId, FuncId)>,
    pairs: Vec<(ExternId, FuncId)>,
}

/// What [`Turn::take`] did with function `at`.
pub(crate) struct Taken {
    at: FuncId,
    changed: bool,
    /// The wrappers its calls need, which are still to be rewritten.
    wrappers: Option<Wrappers>,
}

impl Taken {
    /// Is the function as the program will have it?
    pub(crate) fn is_done(&self) -> bool {
        self.wrappers.is_none()
    }
}

impl Turn {
    /// Is function `at` one [`finish`] still changes, whatever it calls?
    pub(crate) fn is_hook(&self, at: FuncId) -> bool {
        self.pairs.iter().any(|&(_, h)| h == at)
    }

    pub(crate) fn of(program: &Program) -> Turn {
        Turn {
            exit: exit_pair(program),
            pairs: pairs(program),
        }
    }

    /// Rewrites the calls of `func`, function `at`, unless some need a wrapper: those are made once
    /// it is known which. (A hook's own calls stay: it is what the others become.)
    pub(crate) fn take(&self, at: FuncId, func: &mut Function, externs: &[ExternFn]) -> Taken {
        let mut changed = (self.exit).is_some_and(|e| at != e.1 && exit_calls_in(func, e));
        let mut wrappers = match self.is_hook(at) {
            true => None,
            false => wrappers_of(func, externs, &self.pairs),
        };
        if wrappers.as_ref().is_some_and(Wrappers::is_empty) {
            changed |= hook_calls_in(func, externs, &self.pairs, (None, None));
            wrappers = None;
        }
        Taken {
            at,
            changed,
            wrappers,
        }
    }
}

/// The rest of [`run_in`], after a [`Turn`] over each of the functions `of`: makes the wrappers the
/// calls left need (they call the hooks, not the externs), and rewrites those calls.
pub(crate) fn finish(
    program: &mut Program,
    speed: bool,
    of: &[FuncId],
    Turn { pairs, .. }: Turn,
    said: Vec<Taken>,
) -> bool {
    let hooks: Vec<FuncId> = pairs.iter().map(|&(_, h)| h).collect();
    let before = program.funcs.len() as u32;
    let done = said.iter().any(|s| s.changed);
    if pairs.is_empty() {
        return (speed && runtime_wrapper(program)) || done;
    }
    let (callers, found): (Vec<_>, Vec<_>) = (said.into_iter())
        .filter_map(|s| Some((s.at, s.wrappers?)))
        .unzip();
    let mut wrappers = Wrappers::default();
    for found in found {
        wrappers.alloc = wrappers.alloc.or(found.alloc);
        wrappers.realloc = wrappers.realloc.or(found.realloc);
    }
    let alloc = wrappers
        .alloc
        .map(|(e, h)| wrapper_of(program, e, h, ALLOC_WRAPPER));
    let realloc = (wrappers.realloc).map(|(e, h)| wrapper_of(program, e, h, REALLOC_WRAPPER));
    let externs = std::mem::take(&mut program.externs);
    let changed = each_of(program, &callers, |_, f| {
        let changed = hook_calls_in(f, &externs, &pairs, (alloc, realloc));
        (changed, changed)
    })
    .contains(&true);
    program.externs = externs;
    if !speed {
        let own = (hooks.iter().copied().chain(alloc).chain(realloc))
            .filter(|f| f.0 >= before || of.contains(f));
        for f in own.collect::<Vec<_>>() {
            flatten(program, f);
        }
    }
    changed || done
}

/// The wrappers `func` needs for its calls of the allocator externs, if it has any such calls.
fn wrappers_of(
    func: &Function,
    externs: &[ExternFn],
    pairs: &[(ExternId, FuncId)],
) -> Option<Wrappers> {
    let mut found = None;
    for b in &func.blocks {
        let Some((e, hook)) = paired(pairs, &b.term) else {
            continue;
        };
        let found = found.get_or_insert_with(Wrappers::default);
        match wrapped(&externs[e.0 as usize], &b.term) {
            Some(ALLOC_WRAPPER) => found.alloc = Some((e, hook)),
            Some(REALLOC_WRAPPER) => found.realloc = Some((e, hook)),
            _ => {}
        }
    }
    found
}

/// The calls of the allocator externs in `func`, which isn't one of their hooks, made calls of
/// their hooks and the wrappers (of `velt_heap_alloc` and `velt_heap_realloc`).
fn hook_calls_in(
    func: &mut Function,
    externs: &[ExternFn],
    pairs: &[(ExternId, FuncId)],
    (alloc, realloc): (Option<FuncId>, Option<FuncId>),
) -> bool {
    let mut changed = false;
    // Each block's predecessors, counted at the first call rewritten: a rewrite moves no
    // edge (the result's cast block, if any, takes the call's place before `next`).
    let mut preds: Option<Vec<u32>> = None;
    for b in 0..func.blocks.len() {
        let Some((e, hook)) = paired(pairs, &func.blocks[b].term) else {
            continue;
        };
        let ext = &externs[e.0 as usize];
        let wrapper = match wrapped(ext, &func.blocks[b].term) {
            Some(ALLOC_WRAPPER) => alloc,
            Some(_) => realloc,
            None => None,
        };
        match wrapper {
            Some(w) => {
                let Terminator::Call { callee, .. } = &mut func.blocks[b].term else {
                    unreachable!("ICE: heap_calls rewrites a call")
                };
                *callee = Callee::Func(w);
            }
            None => {
                let preds = preds.get_or_insert_with(|| pred_counts(func));
                rewrite(func, b, &ext.params, hook, preds);
            }
        }
        changed = true;
    }
    changed
}

/// What [`run`] does in a debug build, a function at a time (`debug_plan`).
pub(crate) struct Plan {
    pairs: Vec<(ExternId, FuncId)>,
    alloc: Option<FuncId>,
    realloc: Option<FuncId>,
    exit: Option<(FuncId, FuncId)>,
}

impl Plan {
    /// The plan for `program`, with the wrappers added: one no call needs is unused, and goes with
    /// the other unused functions.
    pub(crate) fn new(program: &mut Program) -> Plan {
        let exit = exit_pair(program);
        let pairs = pairs(program);
        let mut wrapper = |extern_: &str, symbol: &str| {
            let (e, hook) = (pairs.iter().copied())
                .find(|(e, _)| program.externs[e.0 as usize].symbol == extern_)?;
            Some(wrapper_of(program, e, hook, symbol))
        };
        let alloc = wrapper("velt_heap_alloc", ALLOC_WRAPPER);
        let realloc = wrapper("velt_heap_realloc", REALLOC_WRAPPER);
        Plan {
            pairs,
            alloc,
            realloc,
            exit,
        }
    }

    /// The functions [`Plan::flatten`] changes: the hooks and wrappers.
    pub(crate) fn flattened(&self) -> Vec<FuncId> {
        let hooks = self.pairs.iter().map(|&(_, h)| h);
        hooks.chain(self.alloc).chain(self.realloc).collect()
    }

    /// The functions [`Plan::run`] may turn calls of what function `id` names into calls of.
    pub(crate) fn answers(&self, id: FuncId, named: &[Const]) -> Vec<FuncId> {
        let mut out = vec![];
        if let Some((exit, check)) = self.exit.filter(|&(_, check)| check != id) {
            if named.contains(&Const::Func(exit)) {
                out.push(check);
            }
        }
        if self.pairs.iter().any(|&(_, h)| h == id) {
            return out;
        }
        for &(e, hook) in &self.pairs {
            if named.contains(&Const::Extern(e)) {
                out.push(hook);
                out.extend(self.alloc.into_iter().chain(self.realloc));
            }
        }
        out
    }

    /// The calls in `func`, function `id`.
    pub(crate) fn run(&self, id: FuncId, func: &mut Function, externs: &[ExternFn]) {
        if let Some(exit) = self.exit.filter(|&(_, check)| check != id) {
            exit_calls_in(func, exit);
        }
        if !self.pairs.iter().any(|&(_, h)| h == id) {
            hook_calls_in(func, externs, &self.pairs, (self.alloc, self.realloc));
        }
    }

    /// The hooks and wrappers in one piece ([`flatten`]), once the functions they call are done.
    pub(crate) fn flatten(&self, program: &mut Program) {
        for f in self.flattened() {
            flatten(program, f);
        }
    }
}

/// The most levels of `@inline("always")` calls [`flatten`] inlines; std's hooks have four.
const FLATTEN_LEVELS: usize = 8;

/// Debug builds, whose code the inliner leaves alone: inlines the `@inline("always")` functions
/// that the hook (or wrapper) `f` calls, and what those call, into it. Every allocation of the
/// program is then one call that calls mimalloc, as the runtime's function was, not a call per
/// function std splits the hook into.
fn flatten(program: &mut Program, f: FuncId) {
    let at = f.0 as usize;
    program.funcs[at].unpack();
    let mut changed = false;
    for _ in 0..FLATTEN_LEVELS {
        let bodies: FxHashMap<usize, Function> = (program.funcs[at].blocks.iter())
            .filter_map(|b| match &b.term {
                Terminator::Call {
                    callee: Callee::Func(c),
                    ..
                } => Some(c.0 as usize),
                _ => None,
            })
            .filter(|&c| c != at && program.funcs[c].inline == Inline::Always)
            .map(|c| (c, program.funcs[c].whole().into_owned()))
            .collect();
        if bodies.values().all(|g| g.blocks.is_empty()) {
            break;
        }
        let mut which = vec![false; program.funcs.len()];
        bodies.keys().for_each(|&c| which[c] = true);
        inline::run_helpers_into(program, at, &which, &bodies);
        changed = true;
    }
    if changed {
        let fold = constfold::Program::of(&[]);
        let func = &mut program.funcs[at];
        constfold::run(&fold, func);
        copyprop::run(func);
        dce::run(&program.aggs, func);
        simplify_cfg::run(func);
    }
}

/// The bytes above which an allocation of a constant size can fail: std's heap hook sends it out
/// of line (std/lang/hooks/heap.velt `REMOVABLE_BYTES`), and without the hooks it takes the
/// wrapper ([`runtime_wrapper`]).
const LARGE: i128 = 1 << 20;

/// Whether the allocation ending a block asks for a constant size above [`LARGE`].
fn large_constant(term: &Terminator) -> bool {
    matches!(
        term,
        Terminator::Call { args, .. }
            if matches!(args.first(), Some(Operand::Const(Const::Int(n), _)) if n.get() > LARGE)
    )
}

/// Without the hooks: every `velt_heap_alloc` that can fail (a run-time size, or a constant one
/// above [`LARGE`]) calls [`ALLOC_WRAPPER`], whose body calls the extern; whether there was one.
fn runtime_wrapper(program: &mut Program) -> bool {
    let Some(e) = program
        .externs
        .iter()
        .position(|e| e.symbol == "velt_heap_alloc")
    else {
        return false;
    };
    let e = ExternId(e as u32);
    let ext = program.externs[e.0 as usize].clone();
    // The wrapper's own call stays (it is what the others become).
    let sites: Vec<(usize, usize)> = (program.funcs.iter().enumerate())
        .filter(|(_, func)| func.symbol != ALLOC_WRAPPER)
        .flat_map(|(f, func)| {
            let ext = &ext;
            (func.blocks.iter().enumerate()).filter_map(move |(b, block)| {
                let calls = matches!(
                    &block.term,
                    Terminator::Call { callee: Callee::Extern(x), .. } if *x == e
                );
                let fails =
                    wrapped(ext, &block.term) == Some(ALLOC_WRAPPER) || large_constant(&block.term);
                (calls && fails).then_some((f, b))
            })
        })
        .collect();
    if sites.is_empty() {
        return false;
    }
    let w = match program.funcs.iter().position(|f| f.symbol == ALLOC_WRAPPER) {
        Some(f) => FuncId(f as u32),
        None => {
            program.funcs.push(calling(&ext, e, ALLOC_WRAPPER));
            FuncId(program.funcs.len() as u32 - 1)
        }
    };
    for (f, b) in sites {
        if let Terminator::Call { callee, .. } = &mut program.funcs[f].blocks[b].term {
            *callee = Callee::Func(w);
        }
    }
    true
}

/// A function `symbol` with `ext`'s signature whose body calls the extern `e` and returns its
/// result, out of line (`Inline::Never`).
fn calling(ext: &ExternFn, e: ExternId, symbol: &str) -> Function {
    let params = ext.params.clone();
    let mut f = Function::new(
        symbol.to_string(),
        params.clone(),
        ext.ret,
        Linkage::Internal,
    );
    f.inline = Inline::Never;
    let result = new_local(&mut f, ext.ret);
    let args = (0..params.len())
        .map(|i| Operand::Copy(Place::local(velt_vir::vir::Local(i as u32))))
        .collect();
    f.blocks = vec![
        BasicBlock {
            stmts: vec![],
            term: Terminator::Call {
                callee: Callee::Extern(e),
                args,
                dest: Some(Place::local(result)),
                next: BlockId(1),
                unwind: None,
            },
        },
        BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Copy(Place::local(result))),
        },
    ];
    f
}

/// The first call of each wrapper (module docs): its extern and that extern's hook.
#[derive(Default)]
struct Wrappers {
    alloc: Option<(ExternId, FuncId)>,
    realloc: Option<(ExternId, FuncId)>,
}

impl Wrappers {
    fn is_empty(&self) -> bool {
        self.alloc.is_none() && self.realloc.is_none()
    }
}

/// The allocator extern `term` calls and its hook, if it calls one that has a hook.
fn paired(pairs: &[(ExternId, FuncId)], term: &Terminator) -> Option<(ExternId, FuncId)> {
    let Terminator::Call {
        callee: Callee::Extern(e),
        ..
    } = term
    else {
        return None;
    };
    pairs.iter().find(|(x, _)| x == e).copied()
}

/// The wrapper the call `term` of `ext` goes through, if not the hook itself (module docs).
fn wrapped(ext: &ExternFn, term: &Terminator) -> Option<&'static str> {
    match ext.symbol.as_str() {
        "velt_heap_alloc" if !constant_size(term) => Some(ALLOC_WRAPPER),
        "velt_heap_realloc" => Some(REALLOC_WRAPPER),
        _ => None,
    }
}

/// Adds the wrapper `symbol` of extern `e`'s `hook` to `program`: `e`'s signature, a body that
/// calls `hook`, out of line (`Inline::Never`).
fn wrapper_of(program: &mut Program, e: ExternId, hook: FuncId, symbol: &str) -> FuncId {
    if let Some(f) = program.funcs.iter().position(|f| f.symbol == symbol) {
        return FuncId(f as u32);
    }
    let ext = &program.externs[e.0 as usize];
    let params = ext.params.clone();
    let mut f = calling(ext, e, symbol);
    let preds = pred_counts(&f);
    rewrite(&mut f, 0, &params, hook, &preds);
    program.funcs.push(f);
    FuncId(program.funcs.len() as u32 - 1)
}

/// The call ending block `b` made a call of `hook`, its pointer operands (`params` are the
/// extern's) cast to `u64` and its pointer result cast back: first thing in `next` when the call
/// is its only way in (`preds`: each block's predecessor count), else in a new block before it.
///
/// A new block goes at the end of the function, and a backend lays blocks out in their order:
/// with one per allocation, every value live across the allocations of a long function (each
/// object `main` keeps to its end) was live in each of those far blocks too. A debug build of
/// 16,000 objects created in one function (bench/compile/stress.sh) peaked at 8.2 GB that way,
/// 1.5 GB with the cast in `next`, and Cranelift took 19 s for it instead of 4.4 s.
fn rewrite(func: &mut Function, b: usize, params: &[Ty], hook: FuncId, preds: &[u32]) {
    let has_locs = !func.locs.is_empty();
    let term_loc = has_locs
        .then(|| func.locs[b].last().cloned().flatten())
        .flatten();
    let Terminator::Call {
        args, dest, next, ..
    } = &func.blocks[b].term
    else {
        unreachable!("ICE: heap_calls rewrites a call")
    };
    let (args, dest, next) = (args.clone(), dest.clone(), *next);
    let mut stmts = vec![];
    let mut new_args = Vec::with_capacity(args.len());
    for (a, ty) in args.into_iter().zip(params) {
        if *ty == Ty::Ptr {
            let t = new_local(func, Ty::U64);
            stmts.push(Stmt::Assign(Place::local(t), Rvalue::Cast(a, Ty::U64)));
            new_args.push(Operand::Copy(Place::local(t)));
        } else {
            new_args.push(a);
        }
    }
    let (new_dest, new_next) = match dest {
        Some(d) => {
            let t = new_local(func, Ty::U64);
            let cast = Stmt::Assign(d, Rvalue::Cast(Operand::Copy(Place::local(t)), Ty::Ptr));
            let n = next.0 as usize;
            if n != 0 && n != b && preds.get(n) == Some(&1) {
                func.blocks[n].stmts.insert(0, cast);
                if has_locs {
                    func.locs[n].insert(0, term_loc);
                }
                (Some(Place::local(t)), next)
            } else {
                (
                    Some(Place::local(t)),
                    cast_block(func, cast, next, term_loc),
                )
            }
        }
        None => (None, next),
    };
    if has_locs {
        let locs = &mut func.locs[b];
        let at = locs.len().saturating_sub(1);
        for _ in &stmts {
            locs.insert(at, term_loc);
        }
    }
    let block = &mut func.blocks[b];
    block.stmts.extend(stmts);
    let Terminator::Call {
        callee,
        args,
        dest,
        next,
        ..
    } = &mut block.term
    else {
        unreachable!("ICE: heap_calls rewrites a call")
    };
    *callee = Callee::Func(hook);
    *args = new_args;
    *dest = new_dest;
    *next = new_next;
}

/// A new block at the end of `func` that runs `cast` and goes to `next`.
fn cast_block(
    func: &mut Function,
    cast: Stmt,
    next: BlockId,
    loc: Option<velt_vir::vir::SrcLoc>,
) -> BlockId {
    let back = BlockId(func.blocks.len() as u32);
    func.blocks.push(BasicBlock {
        stmts: vec![cast],
        term: Terminator::Goto(next),
    });
    if !func.locs.is_empty() {
        func.locs.push(vec![loc, loc]);
    }
    back
}

/// How many edges come into each block of `func`.
fn pred_counts(func: &Function) -> Vec<u32> {
    let mut n = vec![0u32; func.blocks.len()];
    for b in &func.blocks {
        for s in crate::visit::successors(&b.term) {
            if let Some(x) = n.get_mut(s.0 as usize) {
                *x += 1;
            }
        }
    }
    n
}

/// Whether the allocation ending a block asks for a size known here (module docs).
fn constant_size(term: &Terminator) -> bool {
    matches!(
        term,
        Terminator::Call { args, .. } if matches!(args.first(), Some(Operand::Const(..)))
    )
}

fn new_local(func: &mut Function, ty: Ty) -> velt_vir::vir::Local {
    func.locals.push(LocalDecl::new(ty, None));
    velt_vir::vir::Local(func.locals.len() as u32 - 1)
}

#[cfg(test)]
#[path = "heap_calls_tests.rs"]
mod tests;
