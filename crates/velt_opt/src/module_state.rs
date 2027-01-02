//! Module state lookups once per function call (#1571).
//!
//! Every access to a module-level `let` asks the runtime for the module state block,
//! `velt_module_state(&DESC, slot)` (rt_abi.md "Module state"): it takes the module lock unless
//! the thread holds it, finds the block and checks that `slot` is initialized. That is a call
//! with two thread-local lookups, opaque to the backends, at every read and write, so a loop over
//! module state does it each iteration.
//!
//! Within one call of a VIR function the answer cannot change once it has been given:
//! - the block of a descriptor stays the same while the program runs;
//! - the lock, once taken, is held until the poll ends, and a poll never ends inside a call of a
//!   VIR function: an async function or a generator is a poll / resume function that returns at
//!   each suspension, and the next poll that touched module state takes the lock at its start;
//! - a slot found initialized stays initialized.
//!
//! So this pass gives a function two locals per descriptor, `checked` (slots below it were
//! checked in this call; 0 on entry) and `block`, and turns each call into
//! `if checked <= slot { block = velt_module_state(&DESC, slot); checked = slot + 1 }`
//! followed by a copy of `block`. The first lookup after one of a lower slot first looks at
//! the number of slots initialized, which the word before the block holds (rt_abi.md "Module
//! state"): when it covers the function's highest slot, as it does once the initializers ran,
//! `checked` is set for that one, so a function asks once whatever the order of its accesses
//! (#6010), and a call that never gets to a higher slot reads nothing. `checked` is always set to a
//! constant, which lets the backend drop the later tests. The first access asks the runtime as
//! before (an uninitialized
//! slot still stops with its `ReferenceError` at the same point); later ones, in loops too, are a
//! compare and a predictable branch. The executor's `schedBlockOn` (on a JS host `schedHostMain`,
//! which runs the first turn) hands the lock to the tasks, so a function that calls it is left as
//! it is. In a program with a foreign loop, a call that may hand the lock over, directly or
//! through calls of other functions, is a point after which the next lookup asks again
//! (`checked = 0` where the call goes on): a call of the loop's `runReady()` or of `letGo`
//! (sched_foreign_loop.velt, `beforeC`'s hand-over before each C call of the program's own; both
//! never inlined), of `schedBlockOn` or `schedHostMain`, or any indirect call. A program without
//! one is optimized as before (#4942). Runs once the rounds are done, so calls inlined into one
//! function share one lookup.

use velt_vir::vir::{
    BasicBlock, BinOp, BlockId, Callee, Const, ExternId, FuncId, Function, Local, LocalDecl,
    Operand, Place, Program, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::map_probe::region::{predecessors, reverse_postorder};
use crate::srclocs::{prepend_stmts, push_stmt};

/// The symbol of lowering's module state lookup function, `(slot: u64) -> ptr` (velt_vir's
/// lower/module_state.rs, `Access::State`): the hook's call with the program's descriptor. The
/// inliner leaves its calls (they would bring the descriptor into library code, #2943), and this
/// pass caches them as it does the hook's.
pub(crate) const MODULE_STATE: &str = "_Gmodule_state";

/// Lowering's lookup of a slot nothing changes once it is initialized (`Access::Fixed`), which takes no
/// module lock: cached as [`MODULE_STATE`]'s calls are, apart from them, as a block it gave says nothing
/// of the lock.
pub(crate) const MODULE_FIXED: &str = "_Gmodule_fixed";

/// How far before a block the number of its initialized slots is (rt_abi.md "Module state").
const READY_BEFORE: i128 = 8;

/// The runtime functions this pass knows, by id in one program.
#[derive(Clone)]
pub(crate) struct Lookups {
    state: Option<ExternId>,
    /// module_blocks.velt's hook as an entry point of its module's prebuilt object
    /// (`velt_hook_module_state`, velt_common `std_hooks/prebuilt.rs`), which a program without
    /// the executor calls where the build links the object: arguments and result as the hooks'.
    state_entry: Option<ExternId>,
    /// std's hooks for the lookup on a native target (#2196 9c): the executor in Velt's
    /// (sched.velt `schedModuleState`, which takes the lock as the runtime's entry does) and
    /// module_blocks.velt's in a program without the executor. Their address argument is the
    /// descriptor cast to an integer (`desc_static`), their result the block as one.
    state_hooks: [Option<FuncId>; 2],
    /// Per function: may it hand the module lock over ([`releases`]; the executor in Velt's
    /// `schedBlockOn` and, on a JS host, `schedHostMain` do, handing the lock to the tasks)? A
    /// function that calls one is left as it is; with a foreign loop, its lookups after the call
    /// ask again.
    releases: Vec<bool>,
    /// The program has a foreign loop (its `runReady()` or `letGo`), which an indirect call may
    /// reach.
    indirect_releases: bool,
    /// Lowering's lookup function ([`MODULE_STATE`]), whose only argument is the slot.
    state_func: Option<FuncId>,
    /// The same of [`MODULE_FIXED`].
    fixed_func: Option<FuncId>,
}

impl Lookups {
    pub(crate) fn find(program: &Program) -> Lookups {
        let ext = |name: &str| {
            program
                .externs
                .iter()
                .position(|e| e.symbol == name)
                .map(|i| ExternId(i as u32))
        };
        let hook = |name: &str| {
            let symbol = velt_vir::mangle::mangle(name);
            (program.funcs.iter())
                .position(|f| f.symbol == symbol)
                .map(|i| FuncId(i as u32))
        };
        let roots = [
            hook(velt_common::std_hook!(sched_block_on)),
            hook(velt_common::std_hook!(sched_host_main)),
            hook(velt_common::std_hook!(sched_library_main)),
        ];
        let (releases, indirect_releases) = releases(program, roots);
        let lowerings = |name: &str| {
            (program.funcs.iter())
                .position(|f| f.symbol == name && f.params.len() == 1)
                .map(|i| FuncId(i as u32))
        };
        Lookups {
            state: ext("velt_module_state"),
            state_entry: ext(&velt_common::std_hooks::prebuilt::symbol(
                &velt_common::std_hooks::HOOKS[velt_common::std_hooks::hook_index::module_state],
            )),
            state_hooks: [
                hook(velt_common::std_hook!(sched_module_state)),
                hook(velt_common::std_hook!(module_state)),
            ],
            releases,
            indirect_releases,
            state_func: lowerings(MODULE_STATE),
            fixed_func: lowerings(MODULE_FIXED),
        }
    }
}

/// The function named `name` (a caller-location variant too, `_L…`).
fn named(program: &Program, name: &str) -> Option<FuncId> {
    let symbol = velt_vir::mangle::mangle(name);
    let located = format!("{symbol}_L");
    (program.funcs.iter())
        .position(|f| f.symbol == symbol || f.symbol.starts_with(&located))
        .map(|i| FuncId(i as u32))
}

/// Per function, whether it may hand the module lock over, and whether the program has a foreign
/// loop. Without one, only the executor's roots (`schedBlockOn`, `schedHostMain`) do. With one,
/// so do the foreign loop's `runReady()` and `letGo` (both never inlined, so their calls stay),
/// every function that calls one of them or a root (directly, or through calls of other
/// functions), and every function that makes an indirect call.
fn releases(program: &Program, roots: [Option<FuncId>; 3]) -> (Vec<bool>, bool) {
    let n = program.funcs.len();
    let mut out = vec![false; n];
    let run_ready = named(
        program,
        velt_common::std_item!(lang_hooks_sched_foreign_loop_turn, "runReady"),
    );
    let let_go = named(
        program,
        velt_common::std_item!(lang_hooks_sched_foreign_loop, "letGo"),
    );
    if run_ready.is_none() && let_go.is_none() {
        for f in roots.into_iter().flatten() {
            out[f.0 as usize] = true;
        }
        return (out, false);
    }
    let mut work: Vec<usize> = vec![];
    for f in [run_ready, let_go, roots[0], roots[1]]
        .into_iter()
        .flatten()
    {
        out[f.0 as usize] = true;
        work.push(f.0 as usize);
    }
    // Who calls whom, reversed.
    let mut callers: Vec<Vec<usize>> = vec![vec![]; n];
    for (i, f) in program.funcs.iter().enumerate() {
        for b in &f.blocks {
            let Terminator::Call { callee, .. } = &b.term else {
                continue;
            };
            match callee {
                Callee::Func(g) => callers[g.0 as usize].push(i),
                Callee::Ptr(_) if !out[i] => {
                    out[i] = true;
                    work.push(i);
                }
                _ => {}
            }
        }
    }
    while let Some(g) = work.pop() {
        for &c in &callers[g] {
            if !out[c] {
                out[c] = true;
                work.push(c);
            }
        }
    }
    (out, true)
}

/// One `velt_module_state(desc, slot)` call (or std's hook for it): its block, descriptor,
/// slot, destination and the destination's type.
struct Site {
    block: usize,
    desc: Const,
    slot: i128,
    dest: Place,
    ty: Ty,
}

/// The descriptor a hook's address argument `a` holds, in block `b` before its call: the static
/// itself, or a local the block set to it cast to an integer (lowering's `desc_arg`).
fn desc_static(b: &BasicBlock, a: &Operand) -> Option<Const> {
    match a {
        Operand::Const(c @ Const::Static(_), _) => Some(c.clone()),
        Operand::Copy(p) if p.proj.is_empty() => {
            for s in b.stmts.iter().rev() {
                if let Stmt::Assign(to, rv) = s {
                    if to.proj.is_empty() && to.local == p.local {
                        return match rv {
                            Rvalue::Cast(Operand::Const(c @ Const::Static(_), Ty::Ptr), _)
                            | Rvalue::Use(Operand::Const(c @ Const::Static(_), _)) => {
                                Some(c.clone())
                            }
                            _ => None,
                        };
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Cache the module state lookups of `func`; returns whether any call changed.
pub(crate) fn run(lookups: &Lookups, func: &mut Function) -> bool {
    let none = lookups.state.is_none() && lookups.state_entry.is_none();
    let funcs = [lookups.state_func, lookups.fixed_func];
    let hooks = lookups.state_hooks.iter().chain(&funcs);
    if none && hooks.into_iter().all(Option::is_none) {
        return false;
    }
    let mut sites = vec![];
    // In a program with a foreign loop: the blocks a call that may hand the lock over goes on to
    // (or unwinds to), where the next lookup asks again.
    let mut resets: Vec<BlockId> = vec![];
    for (bi, b) in func.blocks.iter().enumerate() {
        let Terminator::Call {
            callee,
            args,
            dest,
            next,
            unwind,
        } = &b.term
        else {
            continue;
        };
        let releases = match callee {
            Callee::Func(f) => lookups.releases.get(f.0 as usize) == Some(&true),
            Callee::Ptr(_) => lookups.indirect_releases,
            _ => false,
        };
        if releases {
            if !lookups.indirect_releases {
                // A root of the executor in a program without a foreign loop.
                return false;
            }
            resets.push(*next);
            resets.extend(*unwind);
            continue;
        }
        let desc = match callee {
            Callee::Extern(e) => {
                if Some(*e) == lookups.state_entry {
                    args.first().and_then(|a| desc_static(b, a))
                } else if Some(*e) == lookups.state {
                    match args.first() {
                        Some(Operand::Const(desc @ Const::Static(_), Ty::Ptr)) => {
                            Some(desc.clone())
                        }
                        _ => None,
                    }
                } else {
                    continue;
                }
            }
            Callee::Func(f) => {
                if funcs.contains(&Some(*f)) {
                    // The descriptor is the function's: the function stands for it.
                    if let ([slot], Some(dest)) = (&args[..], dest) {
                        let ty =
                            (dest.proj.is_empty()).then(|| func.locals[dest.local.0 as usize].ty);
                        match (slot, ty) {
                            (Operand::Const(Const::Int(s), Ty::U64), Some(ty)) => {
                                sites.push(Site {
                                    block: bi,
                                    desc: Const::Func(*f),
                                    slot: s.get(),
                                    dest: dest.clone(),
                                    ty,
                                });
                                continue;
                            }
                            _ => return false,
                        }
                    }
                    return false;
                }
                if !lookups.state_hooks.contains(&Some(*f)) {
                    continue;
                }
                args.first().and_then(|a| desc_static(b, a))
            }
            _ => continue,
        };
        let dest_ty = dest
            .as_ref()
            .filter(|d| d.proj.is_empty())
            .map(|d| func.locals[d.local.0 as usize].ty);
        match (desc, args.get(1), dest, dest_ty) {
            (Some(desc), Some(Operand::Const(Const::Int(slot), Ty::U64)), Some(dest), Some(ty))
                if args.len() == 2 =>
            {
                sites.push(Site {
                    block: bi,
                    desc,
                    slot: slot.get(),
                    dest: dest.clone(),
                    ty,
                })
            }
            _ => return false,
        }
    }
    if !worth_it(func, &sites) {
        return false;
    }
    // One `(checked, block)` pair per descriptor (one per program, but code swapped in by
    // `velt dev` has its own), the block of the lookup's result type (a pointer from the
    // runtime's entry, an integer from std's hooks).
    let mut caches: Vec<(Const, Ty, Local, Local)> = vec![];
    let more = highest_slots(func, &sites, &resets);
    let fixed = lookups.fixed_func.map(Const::Func);
    for (site, more) in sites.into_iter().zip(more) {
        // Read without the lock, the number of slots initialized would have to be read with acquire
        // order, as the lookup does: it asks for each higher slot.
        let more = more.filter(|_| Some(&site.desc) != fixed.as_ref());
        let (checked, block) = match caches.iter().find(|c| c.0 == site.desc && c.1 == site.ty) {
            Some(&(_, _, c, b)) => (c, b),
            None => {
                let c = new_local(func, Ty::U64, "ms.checked");
                let b = new_local(func, site.ty, "ms.block");
                caches.push((site.desc.clone(), site.ty, c, b));
                (c, b)
            }
        };
        rewrite(func, &site, checked, block, more);
    }
    // After a call that may hand the lock over, the next lookup asks again (and takes the lock).
    resets.sort_by_key(|b| b.0);
    resets.dedup();
    for b in resets {
        let forget = (caches.iter())
            .map(|&(_, _, c, _)| Stmt::Assign(Place::local(c), Rvalue::Use(int(0, Ty::U64))))
            .collect();
        prepend_stmts(func, b.0 as usize, forget);
    }
    let init = caches
        .iter()
        .flat_map(|&(_, ty, c, b)| {
            [
                Stmt::Assign(Place::local(c), Rvalue::Use(int(0, Ty::U64))),
                Stmt::Assign(Place::local(b), Rvalue::Use(int(0, ty))),
            ]
        })
        .collect();
    prepend_stmts(func, 0, init);
    true
}

/// The lookups that look at the number of slots initialized before they ask, each with the highest
/// slot the function looks up in its block: those that may come after one of a lower slot, but
/// not always after one of their own slot or a higher one (they ask nothing then), nor always after
/// another that looks at the number (which would have found it high enough, or finds it too low
/// again). `resets`: the blocks where every lookup is forgotten.
fn highest_slots(func: &Function, sites: &[Site], resets: &[BlockId]) -> Vec<Option<i128>> {
    let mut out = vec![None; sites.len()];
    let mut flow = None;
    let mut done: Vec<(&Const, Ty)> = vec![];
    for site in sites {
        if done.contains(&(&site.desc, site.ty)) {
            continue;
        }
        done.push((&site.desc, site.ty));
        let of = |s: &Site| s.desc == site.desc && s.ty == site.ty;
        let mut slots: Vec<Option<i128>> = vec![None; func.blocks.len()];
        for s in sites.iter().filter(|s| of(s)) {
            slots[s.block] = Some(s.slot);
        }
        let highest = slots.iter().flatten().max().copied();
        if slots.iter().flatten().min().copied() == highest {
            continue;
        }
        let (order, preds) =
            flow.get_or_insert_with(|| (reverse_postorder(func), predecessors(func)));
        let known = before(order, preds, &slots, resets);
        let mut looks = vec![None; func.blocks.len()];
        for s in sites.iter().filter(|s| of(s)) {
            let b = &known[s.block];
            if b.lowest < s.slot && b.always < s.slot {
                looks[s.block] = highest;
            }
        }
        let looked = before(order, preds, &looks, resets);
        for (s, more) in sites.iter().zip(&mut out).filter(|(s, _)| of(s)) {
            if looked[s.block].always < 0 {
                *more = looks[s.block];
            }
        }
    }
    out
}

/// The lookups that ran before a block starts.
#[derive(Clone, Copy, PartialEq)]
struct Before {
    /// The lowest slot looked up on some path to it.
    lowest: i128,
    /// The highest slot looked up on every path to it (-1: none).
    always: i128,
}

/// [`Before`] of every block, `slots` being the slot each block's lookup is of.
fn before(
    order: &[usize],
    preds: &[Vec<usize>],
    slots: &[Option<i128>],
    resets: &[BlockId],
) -> Vec<Before> {
    let unseen = Before {
        lowest: i128::MAX,
        always: i128::MAX,
    };
    let mut at = vec![unseen; slots.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for (i, &b) in order.iter().enumerate() {
            let mut now = unseen;
            if i == 0 {
                now.always = -1;
            }
            if resets.contains(&BlockId(b as u32)) {
                now.always = -1;
                changed |= at[b] != now;
                at[b] = now;
                continue;
            }
            for &p in &preds[b] {
                let slot = slots[p];
                now.lowest = now.lowest.min(at[p].lowest).min(slot.unwrap_or(i128::MAX));
                now.always = now.always.min(at[p].always.max(slot.unwrap_or(-1)));
            }
            if at[b] != now {
                at[b] = now;
                changed = true;
            }
        }
    }
    at
}

/// Two lookups, or one that may run more than once per call (in a loop).
fn worth_it(func: &Function, sites: &[Site]) -> bool {
    if sites.len() >= 2 {
        return true;
    }
    let Some(site) = sites.first() else {
        return false;
    };
    let edges: Vec<Vec<usize>> = func
        .blocks
        .iter()
        .map(|b| {
            crate::visit::successors(&b.term)
                .into_iter()
                .map(|s| s.0 as usize)
                .collect()
        })
        .collect();
    crate::scc::on_cycle(&edges)[site.block]
}

/// Block `site.block` ends in the lookup; it becomes
/// `need = checked <= slot; branch need, ask, done` with `ask: block = lookup(..) -> set`,
/// `set: checked = slot + 1 -> done` and `done: dest = block -> next`. With `more`
/// ([`highest_slots`]), `ask` is only reached through
/// `known: branch checked != 0, count, ask`,
/// `count: branch *(block - READY_BEFORE) > more, all, ask` and `all: checked = more + 1 -> done`.
fn rewrite(func: &mut Function, site: &Site, checked: Local, block: Local, more: Option<i128>) {
    let bi = site.block;
    let Terminator::Call {
        callee,
        args,
        next,
        unwind,
        ..
    } = std::mem::replace(&mut func.blocks[bi].term, Terminator::Unreachable)
    else {
        unreachable!("ICE: module state site is not a call")
    };
    let at = func.locs.get(bi).and_then(|l| l.last().copied().flatten());
    let need = new_local(func, Ty::Bool, "ms.need");
    let set = |to: i128| Stmt::Assign(Place::local(checked), Rvalue::Use(int(to, Ty::U64)));
    // The blocks in the order they are added: ask, set, done, then known, count and all.
    let ask = BlockId(func.blocks.len() as u32);
    let (kept, done) = (BlockId(ask.0 + 1), BlockId(ask.0 + 2));
    let call = Terminator::Call {
        callee,
        args,
        dest: Some(Place::local(block)),
        next: kept,
        unwind,
    };
    add_block(func, vec![], call, at);
    add_block(func, vec![set(site.slot + 1)], Terminator::Goto(done), None);
    let copy = Stmt::Assign(
        site.dest.clone(),
        Rvalue::Use(Operand::Copy(Place::local(block))),
    );
    add_block(func, vec![copy], Terminator::Goto(next), None);
    let mut first = ask;
    if let Some(highest) = more {
        first = BlockId(done.0 + 1);
        let (count, all) = (BlockId(first.0 + 1), BlockId(first.0 + 2));
        let branch = |cond: Local, then: BlockId| Terminator::Branch {
            cond: Operand::Copy(Place::local(cond)),
            then,
            els: ask,
        };
        let known = new_local(func, Ty::Bool, "ms.known");
        let test = Rvalue::Binary(
            BinOp::Ne,
            Operand::Copy(Place::local(checked)),
            int(0, Ty::U64),
        );
        let known_stmt = Stmt::Assign(Place::local(known), test);
        add_block(func, vec![known_stmt], branch(known, count), None);
        let mut stmts = vec![];
        let covers = read_covers(func, site.ty, block, highest, &mut stmts);
        add_block(func, stmts, branch(covers, all), None);
        add_block(func, vec![set(highest + 1)], Terminator::Goto(done), None);
    }
    push_stmt(
        func,
        bi,
        Stmt::Assign(
            Place::local(need),
            Rvalue::Binary(
                BinOp::Le,
                Operand::Copy(Place::local(checked)),
                int(site.slot, Ty::U64),
            ),
        ),
        at,
    );
    func.blocks[bi].term = Terminator::Branch {
        cond: Operand::Copy(Place::local(need)),
        then: first,
        els: done,
    };
}

/// Adds `covers = *(block - READY_BEFORE) > highest` to `out`, for a `block` of type `ty`.
fn read_covers(
    func: &mut Function,
    ty: Ty,
    block: Local,
    highest: i128,
    out: &mut Vec<Stmt>,
) -> Local {
    let copy = |l: Local| Operand::Copy(Place::local(l));
    let mut at = block;
    if ty != Ty::Ptr {
        at = new_local(func, Ty::Ptr, "ms.at");
        out.push(Stmt::Assign(
            Place::local(at),
            Rvalue::Cast(copy(block), Ty::Ptr),
        ));
    }
    let word = new_local(func, Ty::Ptr, "ms.word");
    let before = int(-READY_BEFORE, Ty::I64);
    out.push(Stmt::Assign(
        Place::local(word),
        Rvalue::Binary(BinOp::PtrAdd, copy(at), before),
    ));
    let count = Place {
        local: word,
        proj: [Proj::Deref(Ty::U64)].into(),
    };
    let covers = new_local(func, Ty::Bool, "ms.covers");
    out.push(Stmt::Assign(
        Place::local(covers),
        Rvalue::Binary(BinOp::Gt, Operand::Copy(count), int(highest, Ty::U64)),
    ));
    covers
}

fn int(v: i128, ty: Ty) -> Operand {
    Operand::Const(Const::int(v), ty)
}

fn new_local(func: &mut Function, ty: Ty, name: &str) -> Local {
    func.locals.push(LocalDecl::new(ty, Some(name.into())));
    Local(func.locals.len() as u32 - 1)
}

/// Append a block (its terminator at `at`); returns its id.
fn add_block(
    func: &mut Function,
    stmts: Vec<Stmt>,
    term: Terminator,
    at: Option<velt_vir::vir::SrcLoc>,
) -> BlockId {
    if !func.locs.is_empty() {
        let mut locs = vec![None; stmts.len()];
        locs.push(at);
        func.locs.push(locs);
    }
    func.blocks.push(BasicBlock { stmts, term });
    BlockId(func.blocks.len() as u32 - 1)
}

#[cfg(test)]
#[path = "module_state_tests.rs"]
mod tests;
