//! A closure's environment that does not outlive the function making it lies in that function's
//! frame (`env_frames`).
//!
//! Lowering puts the environment of a closure that is only ever called where it is made into the
//! frame (velt_vir's frame_envs.rs). One that a maker returns (`const draw = setup(given);
//! draw();`) is on the heap: what becomes of it shows only once the maker is inlined. By then
//! its whole life is often in one function: allocated, its code called directly, dropped through
//! the drop entry of its header. This pass runs after the rounds of inlining and finds those.
//!
//! An environment qualifies when every local that points into it points into nothing else (or is
//! null), and each of those locals is only
//! - read or written through, never over the header's drop entry,
//! - compared,
//! - given to a function that keeps no pointer it is given (`escapes`): the closure's own code,
//! - given to the drop function in the header, or to the allocator's free where that was inlined.
//!
//! So no pointer to it is left anywhere when the function returns, or when the allocation runs
//! again (no such local is live there). The allocation then becomes the address of a local, and
//! its drop a call of a copy of the drop function that frees nothing and is never queued
//! (`$frame`): the count before the environment stays, and is counted as it was, so a function
//! that takes a second reference for a while is right. What the closure captured is dropped where
//! and when it was.

#[cfg(test)]
mod tests;

use rustc_hash::FxHashMap;
use velt_vir::vir::{
    AggLayout, BinOp, BlockId, Callee, Const, ExternId, FuncId, Function, Inline, Linkage, Local,
    LocalDecl, Operand, Place, Program, Rvalue, Stmt, Terminator, Ty,
};

use crate::escapes::{uses, Kept};
use crate::fresh::access::{self, Touch};
use crate::locals::Usage;
use crate::srclocs::push_stmt;
use crate::visit::{stmt_operands, stmt_places, successors, term_places, PlaceUse};
use crate::{callgraph, constfold, copyprop, dce, simplify_cfg, Served};

/// The count's bytes, in front of the environment.
const COUNT: i128 = 8;
/// The largest block that moves into a frame, which a recursion has once a level.
const LARGEST: i128 = 256;
/// What the symbol of a drop function that frees nothing ends with.
const FRAME: &str = "$frame";

/// What the pass asks of the program.
struct Env<'p> {
    aggs: &'p [AggLayout],
    alloc: ExternId,
    free: ExternId,
    /// Per function: whether it is the drop function of an environment.
    drops: Vec<bool>,
}

/// An allocation that can lie in the frame.
struct Found {
    /// The block that allocates it.
    at: usize,
    size: i128,
    /// The locals pointing into it, with their offsets in the block.
    inside: FxHashMap<Local, i128>,
    /// The aggregate it is written as.
    view: Option<Ty>,
    /// Its drop function.
    drop: Option<FuncId>,
    /// The locals its drop entry is read into, and nothing else.
    entries: Vec<Local>,
    /// The blocks that end in a drop of it, and those that free it.
    dropped: Vec<usize>,
    freed: Vec<usize>,
}

/// Move the environments that qualify into their functions' frames; returns whether any was.
pub(crate) fn run(program: &mut Program, served: Served) -> bool {
    let ext = |symbol: &str| {
        let at = program.externs.iter().position(|e| e.symbol == symbol);
        at.map(|i| ExternId(i as u32))
    };
    let (Some(alloc), Some(free)) = (ext("velt_heap_alloc"), ext("velt_heap_free")) else {
        return false;
    };
    let drops: Vec<bool> = (program.funcs.iter())
        .map(|f| f.symbol.starts_with("_Genv_drop_") && f.params == [Ty::Ptr] && f.has_body())
        .collect();
    if !drops.contains(&true) {
        return false;
    }
    let mut kept = Kept::default();
    let mut found: Vec<(usize, Vec<Found>)> = vec![];
    let env = Env {
        aggs: &program.aggs,
        alloc,
        free,
        drops,
    };
    for (i, f) in program.funcs.iter().enumerate() {
        if !f.has_body() || !served.optimizes(f) {
            continue;
        }
        let f = f.whole();
        if !makes_env(&env, &f) {
            continue;
        }
        let of = find(program, &env, &mut kept, &f);
        if !of.is_empty() {
            found.push((i, of));
        }
    }
    let mut copies: FxHashMap<FuncId, Option<FuncId>> = FxHashMap::default();
    let mut changed = vec![];
    for (i, of) in found {
        let mut any = false;
        for e in of {
            let drop = match e.drop {
                Some(d) if !e.dropped.is_empty() => {
                    let copy = *(copies.entry(d))
                        .or_insert_with(|| frame_drop(program, &mut kept, d, free));
                    let Some(copy) = copy else { continue };
                    Some((d, copy))
                }
                _ => None,
            };
            let frame = frame_ty(program, &e);
            program.funcs[i].unpack();
            move_in(&mut program.funcs[i], &e, frame, drop);
            any = true;
        }
        if any {
            changed.push(i);
        }
    }
    if changed.is_empty() {
        return false;
    }
    let signatures = callgraph::signatures(program);
    let fold = constfold::Program::of(&signatures);
    for i in changed {
        let func = &mut program.funcs[i];
        constfold::run(&fold, func);
        copyprop::run(func);
        dce::run(&program.aggs, func);
        simplify_cfg::run(func);
    }
    true
}

/// Does `f` allocate and store an environment's drop function?
fn makes_env(env: &Env, f: &Function) -> bool {
    let mut stmts = f.blocks.iter().flat_map(|b| &b.stmts);
    let allocates = |b: &velt_vir::vir::BasicBlock| matches!(&b.term, Terminator::Call { callee: Callee::Extern(e), .. } if *e == env.alloc);
    f.blocks.iter().any(allocates)
        && stmts.any(|s| matches!(s, Stmt::Assign(p, rv) if !p.proj.is_empty() && env_drop(env, rv).is_some()))
}

/// The drop function of an environment that `rv` is the address of.
fn env_drop(env: &Env, rv: &Rvalue) -> Option<FuncId> {
    match rv {
        Rvalue::Use(Operand::Const(Const::Func(d), _)) if env.drops[d.0 as usize] => Some(*d),
        _ => None,
    }
}

/// The integer constant `op`.
fn constant(op: &Operand) -> Option<i128> {
    match op {
        Operand::Const(Const::Int(i), _) => Some(i.get()),
        _ => None,
    }
}

/// The local that is the whole value of `op`.
fn whole(op: &Operand) -> Option<Local> {
    match op {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

/// The offset in the block of the pointer `rv` makes of one into it. `Err`: a pointer into it at
/// no known offset.
fn derived(
    aggs: &[AggLayout],
    inside: &FxHashMap<Local, i128>,
    rv: &Rvalue,
) -> Result<Option<i128>, ()> {
    let of = |op: &Operand| whole(op).and_then(|l| inside.get(&l).copied());
    match rv {
        Rvalue::Use(a) | Rvalue::Cast(a, Ty::Ptr) => Ok(of(a)),
        Rvalue::Binary(BinOp::PtrAdd, a, by) => match (of(a), constant(by)) {
            (None, _) => Ok(None),
            (Some(at), Some(by)) => Ok(Some(at + by)),
            (Some(_), None) => Err(()),
        },
        Rvalue::AddrOf(p) => match inside.get(&p.local) {
            None => Ok(None),
            Some(&at) => match access::of(aggs, at, p) {
                // The address of what a pointer in the block points at is none into it.
                Touch::At(a) if a.through => Ok(None),
                Touch::At(a) => Ok(Some(a.lo)),
                _ => Err(()),
            },
        },
        _ => Ok(None),
    }
}

/// The locals that point into the block `first` points at, offset `at`, each with its offset.
/// `None` where one may point at different places of it.
fn pointers(
    aggs: &[AggLayout],
    usage: &Usage,
    f: &Function,
    first: (Local, i128),
) -> Option<FxHashMap<Local, i128>> {
    let mut inside: FxHashMap<Local, i128> = FxHashMap::default();
    inside.insert(first.0, first.1);
    loop {
        let before = inside.len();
        for s in f.blocks.iter().flat_map(|b| &b.stmts) {
            let Stmt::Assign(dst, rv) = s else { continue };
            let Some(at) = derived(aggs, &inside, rv).ok()? else {
                continue;
            };
            if !dst.proj.is_empty()
                || !usage.is_register(dst.local)
                || (dst.local.0 as usize) < f.params.len()
            {
                return None;
            }
            if *inside.entry(dst.local).or_insert(at) != at {
                return None;
            }
        }
        if inside.len() == before {
            return Some(inside);
        }
    }
}

/// The environments `f` allocates that can lie in its frame.
fn find(program: &Program, env: &Env, kept: &mut Kept, f: &Function) -> Vec<Found> {
    let usage = Usage::of(f);
    let mut out = vec![];
    for (at, b) in f.blocks.iter().enumerate() {
        let Terminator::Call {
            callee: Callee::Extern(e),
            args,
            dest: Some(to),
            unwind: None,
            ..
        } = &b.term
        else {
            continue;
        };
        let (Some(size), Some(COUNT)) = (
            args.first().and_then(constant),
            args.get(1).and_then(constant),
        ) else {
            continue;
        };
        let fits = size > COUNT && size <= LARGEST && to.proj.is_empty();
        if *e != env.alloc || !fits || !usage.is_register(to.local) {
            continue;
        }
        let Some(inside) = pointers(env.aggs, &usage, f, (to.local, 0)) else {
            continue;
        };
        let mut it = Found {
            at,
            size,
            inside,
            view: None,
            drop: None,
            entries: vec![],
            dropped: vec![],
            freed: vec![],
        };
        if stays(program, env, kept, (f, &usage), &mut it) && !live_in(f, &it) {
            out.push(it);
        }
    }
    out
}

/// Whether nothing holds a pointer into `it` once `f` has returned (module docs); fills in the
/// rest of `it`.
fn stays(
    program: &Program,
    env: &Env,
    kept: &mut Kept,
    (f, usage): (&Function, &Usage),
    it: &mut Found,
) -> bool {
    let holds = |op: &Operand| whole(op).is_some_and(|l| it.inside.contains_key(&l));
    let (mut view, mut drop, mut entries) = (None, None, vec![]);
    for s in f.blocks.iter().flat_map(|b| &b.stmts) {
        let Stmt::Assign(dst, rv) = s else {
            // Bytes copied or filled may be the header's.
            let mut any = false;
            stmt_operands(s, &mut |op| any |= holds(op));
            if any {
                return false;
            }
            continue;
        };
        if dst.proj.is_empty() && it.inside.contains_key(&dst.local) {
            // Another block's pointer, or a value that is none.
            let own = derived(env.aggs, &it.inside, rv) != Ok(None);
            let null = matches!(rv, Rvalue::Use(Operand::Const(c, _)) if *c == Const::ZERO);
            if !own && !null {
                return false;
            }
            continue;
        }
        if let Some(&at) = it.inside.get(&dst.local) {
            let Touch::At(a) = access::of(env.aggs, at, dst) else {
                return false;
            };
            let end = a.lo + access::size(env.aggs, a.ty);
            if !a.through && (a.lo < 0 || end > it.size) {
                return false;
            }
            if !a.through && a.lo < COUNT + 8 && end > COUNT {
                // Over the drop entry: only its one value.
                match env_drop(env, rv) {
                    Some(d) if a.lo == COUNT && drop.is_none_or(|known| known == d) => {
                        drop = Some(d);
                        view = a.view.filter(|_| a.base == COUNT).map(Ty::Agg);
                    }
                    _ => return false,
                }
            }
        }
        match rv {
            Rvalue::Binary(BinOp::Eq | BinOp::Ne, ..) => {}
            Rvalue::AddrOf(_) if derived(env.aggs, &it.inside, rv) != Ok(None) => return false,
            _ => {
                let mut any = false;
                crate::visit::rvalue_operands(rv, &mut |op| any |= holds(op));
                if any {
                    return false;
                }
            }
        }
        // `d = (*env).drop`, which is only ever read from there.
        if let (Rvalue::Use(Operand::Copy(p)), true) = (rv, dst.proj.is_empty()) {
            let from = it.inside.get(&p.local);
            if let Some(Touch::At(a)) = from.map(|at| access::of(env.aggs, *at, p)) {
                let entry = a.lo == COUNT && a.ty == Ty::Ptr && !a.through;
                if entry && usage.is_register(dst.local) {
                    entries.push(dst.local);
                }
            }
        }
    }
    let Some(drop) = drop else { return false };
    // Given nothing else anywhere.
    let read = entries.clone();
    entries.retain(|d| {
        let times = read.iter().filter(|r| *r == d).count();
        usage.get(*d).defs as usize == times
    });
    let (mut dropped, mut freed) = (vec![], vec![]);
    for (bi, b) in f.blocks.iter().enumerate() {
        match &b.term {
            _ if bi == it.at => {}
            Terminator::Return(op) if holds(op) => return false,
            Terminator::Call {
                callee, args, dest, ..
            } => {
                let to = dest.as_ref().filter(|d| d.proj.is_empty());
                if to.is_some_and(|d| it.inside.contains_key(&d.local)) {
                    return false;
                }
                if matches!(callee, Callee::Ptr(t) if holds(&t.target)) {
                    return false;
                }
                let at = |i: usize| (args.get(i).and_then(whole)).and_then(|l| it.inside.get(&l));
                if !(0..args.len()).any(|i| at(i).is_some()) {
                    continue;
                }
                let drops = match callee {
                    Callee::Func(g) => *g == drop,
                    Callee::Ptr(t) => whole(&t.target).is_some_and(|d| entries.contains(&d)),
                    Callee::Extern(_) => false,
                };
                if drops {
                    if args.len() != 1 || at(0) != Some(&COUNT) {
                        return false;
                    }
                    dropped.push(bi);
                    continue;
                }
                match callee {
                    Callee::Extern(e) if *e == env.free => {
                        let whole_block = args.get(1).and_then(constant) == Some(it.size);
                        if at(0) != Some(&0) || !whole_block {
                            return false;
                        }
                        freed.push(bi);
                    }
                    Callee::Func(g) => {
                        let mut given = (0..args.len()).filter(|i| at(*i).is_some());
                        if !given.all(|i| kept.stays(program, *g, i)) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            _ => {}
        }
    }
    (it.view, it.drop, it.entries) = (view, Some(drop), entries);
    (it.dropped, it.freed) = (dropped, freed);
    true
}

/// Whether a pointer into the environment of an earlier run of the allocation is still read after
/// it runs again: one of `it.inside` is live where block `it.at` allocates.
fn live_in(f: &Function, it: &Found) -> bool {
    let number: FxHashMap<Local, usize> =
        it.inside.keys().enumerate().map(|(i, l)| (*l, i)).collect();
    if number.len() > 64 {
        return true;
    }
    let back = |live: &mut u64, places: &[(Local, bool)]| {
        for (l, _) in places.iter().filter(|p| p.1) {
            *live &= !(1 << number[l]);
        }
        for (l, _) in places.iter().filter(|p| !p.1) {
            *live |= 1 << number[l];
        }
    };
    let note = |into: &mut Vec<(Local, bool)>, p: &Place, how: PlaceUse| {
        if number.contains_key(&p.local) {
            into.push((p.local, how == PlaceUse::Write && p.proj.is_empty()));
        }
    };
    let mut live_in = vec![0u64; f.blocks.len()];
    let mut places = vec![];
    loop {
        let mut grew = false;
        for (bi, b) in f.blocks.iter().enumerate().rev() {
            let mut live = (successors(&b.term).iter()).fold(0, |l, s| l | live_in[s.0 as usize]);
            places.clear();
            term_places(&b.term, &mut |p, how| note(&mut places, p, how));
            back(&mut live, &places);
            if bi == it.at && live != 0 {
                return true;
            }
            for s in b.stmts.iter().rev() {
                places.clear();
                stmt_places(s, &mut |p, how| note(&mut places, p, how));
                back(&mut live, &places);
            }
            grew |= live_in[bi] | live != live_in[bi];
            live_in[bi] |= live;
        }
        if !grew {
            return false;
        }
    }
}

/// The type of the local `it` becomes: the count, then the environment.
fn frame_ty(program: &mut Program, it: &Found) -> Ty {
    let env = it.view.filter(|t| {
        let (size, align) = program.size_align(*t);
        i128::from(size) + COUNT == it.size && align == 8
    });
    let fields = match env {
        Some(t) => vec![(Ty::U64, 0), (t, COUNT as u32)],
        None => (0..it.size as u32 / 8).map(|i| (Ty::U64, i * 8)).collect(),
    };
    let layout = AggLayout {
        name: "environment in a frame".into(),
        size: it.size as u32,
        align: 8,
        fields,
    };
    let same = |a: &AggLayout| a.name == layout.name && a.fields == layout.fields;
    let at = program.aggs.iter().position(same).unwrap_or_else(|| {
        program.aggs.push(layout);
        program.aggs.len() - 1
    });
    Ty::Agg(velt_vir::vir::AggId(at as u32))
}

/// Puts `it` into a local of type `ty` of `f`. `drop`: its drop function and the copy of it that
/// frees nothing.
fn move_in(f: &mut Function, it: &Found, ty: Ty, drop: Option<(FuncId, FuncId)>) {
    let frame = Local(f.locals.len() as u32);
    f.locals.push(LocalDecl::new(ty, None));
    let Terminator::Call {
        dest: Some(to),
        next,
        ..
    } = f.blocks[it.at].term.clone()
    else {
        return;
    };
    let at = f.term_loc(it.at);
    let address = Rvalue::AddrOf(Place::local(frame));
    push_stmt(f, it.at, Stmt::Assign(to, address), at);
    f.blocks[it.at].term = Terminator::Goto(next);
    if let Some((heap, copy)) = drop {
        let entry = || Rvalue::Use(Operand::Const(Const::Func(heap), Ty::Ptr));
        for s in f.blocks.iter_mut().flat_map(|b| &mut b.stmts) {
            if let Stmt::Assign(dst, rv) = s {
                if dst.proj.is_empty() && it.entries.contains(&dst.local) {
                    *rv = entry();
                }
            }
        }
        for &b in &it.dropped {
            if let Terminator::Call { callee, .. } = &mut f.blocks[b].term {
                *callee = Callee::Func(copy);
            }
        }
    }
    for &b in &it.freed {
        skip_call(f, b);
    }
}

/// Goes on after the call that ends block `b`, without it.
fn skip_call(f: &mut Function, b: usize) {
    if let Terminator::Call { next, .. } = f.blocks[b].term {
        f.blocks[b].term = Terminator::Goto(next);
    }
}

/// A copy of the environments' drop function `drop` for one in a frame: it frees nothing, and
/// where drops nest deep it drops all the same and does not put the environment on std's queue,
/// which would drop it after the frame is gone. `None`: its code is of another shape.
fn frame_drop(
    program: &mut Program,
    kept: &mut Kept,
    drop: FuncId,
    free: ExternId,
) -> Option<FuncId> {
    let queue = velt_vir::mangle::mangle(velt_common::std_hook!(drop_queue));
    let mut g = program.func(drop).whole().into_owned();
    g.symbol = format!("{}{FRAME}", g.symbol);
    g.linkage = Linkage::Internal;
    g.inline = Inline::Default;
    let usage = Usage::of(&g);
    let inside = pointers(&program.aggs, &usage, &g, (Local(0), COUNT))?;
    for b in 0..g.blocks.len() {
        let Terminator::Call { callee, args, .. } = &g.blocks[b].term else {
            continue;
        };
        match callee {
            Callee::Extern(e) if *e == free => {
                let of = args.first().and_then(whole);
                if of.and_then(|l| inside.get(&l)) == Some(&0) {
                    skip_call(&mut g, b);
                }
            }
            Callee::Func(q) if program.func(*q).symbol == queue => go_round(&mut g, b)?,
            _ => {}
        }
    }
    simplify_cfg::run(&mut g);
    dce::run(&program.aggs, &mut g);
    let seen = uses(&g, &[Local(0)])?;
    let handed_on = |(f, i, _): &(FuncId, u32, u64)| kept.stays(program, *f, *i as usize);
    if seen.escaped != 0 || !seen.handed.iter().all(handed_on) {
        return None;
    }
    program.funcs.push(g);
    Some(FuncId(program.funcs.len() as u32 - 1))
}

/// Every test that leads to block `b` takes its other arm.
fn go_round(g: &mut Function, b: usize) -> Option<()> {
    let b = BlockId(b as u32);
    for p in 0..g.blocks.len() {
        if !successors(&g.blocks[p].term).contains(&b) {
            continue;
        }
        let Terminator::Branch { then, els, .. } = g.blocks[p].term else {
            return None;
        };
        let other = if then == b { els } else { then };
        g.blocks[p].term = Terminator::Goto(other);
        if other == b {
            return None;
        }
    }
    Some(())
}
