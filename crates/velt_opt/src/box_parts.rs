//! A function that returns a counted object it has just made hands its parts to callers that only
//! read them (#5970).
//!
//! A tuple type that is written in place somewhere, and copied somewhere, is counted in the whole
//! program (velt_vir's lower/boxing/tuples.rs), so a function returning `[x, x + 1]` allocates one
//! at every call, also for a caller that only destructures it. Inlined, the object goes
//! (`heap_sroa`); a function that is not inlined keeps it. For such a function this pass makes a
//! copy that writes the object's parts where its caller says, and gives a caller the allocation:
//!
//! ```text
//! p = call f(x) -> b       =>    call f$parts(x, &parts) -> b1
//!                                b1: h = velt_heap_alloc(size, align) -> b2
//!                                b2: *h = 1; p = h + 8; *p = parts; goto b
//! ```
//!
//! `heap_sroa` then replaces the object where it never leaves the caller. Where it doesn't, the
//! call stays as it was: the caller is changed in a copy, which is kept only for the calls whose
//! object went. So no program allocates more, and one that keeps every such object is unchanged.
//!
//! **Which functions.** Every value a function returns is an object it allocated, 8 bytes in (the
//! count is in front), nothing but the count (1) and the parts was stored in it, and no other
//! mention of it is left: it is not passed on, stored, compared or released. On no path is one
//! allocated after another, so the parts of two are never mixed. The pointers to one form a set
//! of locals connected by copies and constant offsets, as `heap_sroa`'s webs.
//!
//! Runs once the rounds are done: a function that was inlined everywhere is gone by then.

#[cfg(test)]
#[path = "box_parts_tests.rs"]
mod tests;

use rustc_hash::FxHashMap;

use velt_vir::vir::{
    AggLayout, BasicBlock, BinOp, BlockId, Callee, Const, FuncId, Function, Linkage, Local,
    LocalDecl, Operand, ParamAttrs, Place, Program, Proj, Rvalue, SrcLoc, Stmt, Terminator, Ty,
};

use crate::heap_sroa::{self, Allocator};
use crate::srclocs::{push_stmt, retain_stmts};
use crate::visit::{derefs, places_mut, stmt_places, successors, term_places};

/// The count in front of a counted object.
const HEADER: i128 = 8;

/// A function's copy that writes the parts of the object the function returns.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    copy: FuncId,
    /// The object without its count.
    ty: Ty,
    size: i128,
    align: i128,
}

/// Adds the copies of the functions that return an object they made and that are called by name;
/// what each function's callers need to know of its copy.
pub(crate) fn copies(
    program: &mut Program,
    optimized: impl Fn(&Function) -> bool,
) -> Vec<Option<Parts>> {
    let mut out = vec![None; program.funcs.len()];
    let changing = heap_sroa::changing(program);
    let Some(allocator) = Allocator::find(program, &changing) else {
        return out;
    };
    let mut called = vec![false; program.funcs.len()];
    for f in program.funcs.iter().filter(|f| optimized(f)) {
        for c in crate::callgraph::direct_calls(f) {
            called[c.0 as usize] = true;
        }
    }
    for f in 0..out.len() {
        if !called[f] {
            continue;
        }
        let Some((body, ty, size, align)) = copy_of(&program.aggs, allocator, &program.funcs[f])
        else {
            continue;
        };
        let copy = FuncId(program.funcs.len() as u32);
        program.funcs.push(body);
        out[f] = Some(Parts {
            copy,
            ty,
            size,
            align,
        });
    }
    out
}

/// Calls the copies (`parts`, by function) from `func` where that saves the object; whether any
/// call changed.
pub(crate) fn run(
    aggs: &[AggLayout],
    allocator: Allocator,
    parts: &[Option<Parts>],
    func: &mut Function,
) -> bool {
    let mut calls: Vec<(usize, Parts)> = (func.blocks.iter().enumerate())
        .filter_map(|(b, block)| match &block.term {
            Terminator::Call {
                callee: Callee::Func(f),
                dest: Some(dest),
                ..
            } if dest.proj.is_empty() => Some((b, parts.get(f.0 as usize).copied().flatten()?)),
            _ => None,
        })
        .collect();
    // The calls whose object stayed are left out, and the others tried again without them.
    while !calls.is_empty() {
        let mut trial = func.clone();
        let made: Vec<Local> = (calls.iter())
            .map(|&(b, p)| call_copy(&mut trial, allocator, b, p))
            .collect();
        heap_sroa::run_late(aggs, Some(allocator), &mut trial);
        let kept = |l: &Local| {
            trial.blocks.iter().any(|b| {
                matches!(&b.term, Terminator::Call { callee: Callee::Extern(e), dest: Some(d), .. }
                    if *e == allocator.alloc && d.local == *l)
            })
        };
        let gone: Vec<bool> = made.iter().map(|l| !kept(l)).collect();
        if gone.iter().all(|g| *g) {
            *func = trial;
            return true;
        }
        let mut gone = gone.into_iter();
        calls.retain(|_| gone.next() == Some(true));
    }
    false
}

/// The call that ends block `b` calls the copy `p`, and the object is made after it (module docs);
/// the local the allocation gives.
fn call_copy(func: &mut Function, allocator: Allocator, b: usize, p: Parts) -> Local {
    let at = func.locs.get(b).and_then(|l| l.last().copied().flatten());
    let parts = new_local(func, p.ty);
    let to = new_local(func, Ty::Ptr);
    let block = new_local(func, Ty::Ptr);
    let object = new_local(func, Ty::Ptr);
    let first = BlockId(func.blocks.len() as u32);
    let addr = Rvalue::AddrOf(Place::local(parts));
    push_stmt(func, b, Stmt::Assign(Place::local(to), addr), at);
    let Terminator::Call {
        callee,
        args,
        dest,
        next,
        ..
    } = &mut func.blocks[b].term
    else {
        unreachable!("ICE: the call of an object's maker is no call")
    };
    *callee = Callee::Func(p.copy);
    args.push(copy(to));
    let (dest, next) = (dest.take(), std::mem::replace(next, first));
    let alloc = Terminator::Call {
        callee: Callee::Extern(allocator.alloc),
        args: vec![int(p.size, Ty::U64), int(p.align, Ty::U64)],
        dest: Some(Place::local(block)),
        next: BlockId(first.0 + 1),
        unwind: None,
    };
    let mut stmts = vec![
        Stmt::Assign(behind(block, Ty::U64), Rvalue::Use(int(1, Ty::U64))),
        Stmt::Assign(
            Place::local(object),
            Rvalue::Binary(BinOp::PtrAdd, copy(block), int(HEADER, Ty::I64)),
        ),
        Stmt::Assign(behind(object, p.ty), Rvalue::Use(copy(parts))),
    ];
    stmts.extend(dest.map(|d| Stmt::Assign(d, Rvalue::Use(copy(object)))));
    let term = Terminator::Goto(next);
    add_block(func, vec![], alloc, at);
    add_block(func, stmts, term, at);
    block
}

/// The copy of `f` that writes the parts of the object it returns through a further param, with
/// the object's type and its block's size and alignment; `None` for a function the module docs
/// leave out.
fn copy_of(
    aggs: &[AggLayout],
    allocator: Allocator,
    f: &Function,
) -> Option<(Function, Ty, i128, i128)> {
    if f.ret != Ty::Ptr || f.is_poll || f.cold || f.c_abi.is_some() || f.blocks.is_empty() {
        return None;
    }
    let web = Web::of(allocator, f)?;
    let ty = web.object(aggs, f)?;
    let mut body = f.clone();
    body.symbol = format!("{}$parts", f.symbol);
    body.linkage = Linkage::Internal;
    body.ret = Ty::Unit;
    // The param's local comes after the other params': the one there moves to the end.
    let to = Local(f.params.len() as u32);
    let moved = Local(f.locals.len() as u32);
    body.locals.push(LocalDecl::new(Ty::Ptr, None));
    body.locals.swap(to.0 as usize, moved.0 as usize);
    places_mut(&mut body, &mut |p| {
        if p.local == to {
            p.local = moved;
        }
    });
    let offset = |l: Local| match l == moved {
        true => web.offsets.get(&to),
        false if l == to => None,
        false => web.offsets.get(&l),
    };
    body.params.push(Ty::Ptr);
    if !body.param_attrs.is_empty() {
        body.param_attrs.push(ParamAttrs {
            noalias: true,
            nonnull: true,
            dereferenceable: (web.size - HEADER) as u64,
            ..ParamAttrs::default()
        });
    }
    for b in 0..body.blocks.len() {
        // The count, and the pointers to it.
        retain_stmts(&mut body, b, |s| match s {
            Stmt::Assign(p, _) => offset(p.local).is_none_or(|o| *o >= HEADER),
            _ => true,
        });
        let block = &mut body.blocks[b];
        for s in &mut block.stmts {
            let Stmt::Assign(p, rv) = s else { continue };
            if let (true, Some(&o)) = (p.proj.is_empty(), offset(p.local)) {
                *rv = match o - HEADER {
                    0 => Rvalue::Use(copy(to)),
                    past => Rvalue::Binary(BinOp::PtrAdd, copy(to), int(past, Ty::I64)),
                };
            }
        }
        match &mut block.term {
            Terminator::Return(v) => *v = Operand::Const(Const::Unit, Ty::Unit),
            Terminator::Call {
                dest: Some(d),
                next,
                ..
            } if d.proj.is_empty() && offset(d.local).is_some() => {
                block.term = Terminator::Goto(*next);
            }
            _ => {}
        }
    }
    Some((body, ty, web.size, web.align))
}

/// The pointers to the objects a function returns.
struct Web {
    /// How far into the object's block each one points.
    offsets: FxHashMap<Local, i128>,
    size: i128,
    align: i128,
}

impl Web {
    /// Those of `f`, if it returns only objects it made and does nothing else with them (module
    /// docs).
    fn of(allocator: Allocator, f: &Function) -> Option<Web> {
        let mut web = Web::from_returns(f)?;
        let mut makers = vec![];
        for (b, block) in f.blocks.iter().enumerate() {
            let Terminator::Call {
                callee, args, dest, ..
            } = &block.term
            else {
                continue;
            };
            let Some(d) = dest.as_ref().filter(|d| web.offsets.contains_key(&d.local)) else {
                continue;
            };
            let made = d.proj.is_empty()
                && web.offsets[&d.local] == 0
                && *callee == Callee::Extern(allocator.alloc);
            let (true, [Operand::Const(Const::Int(size), _), Operand::Const(Const::Int(align), _)]) =
                (made, &args[..])
            else {
                return None;
            };
            if !makers.is_empty() && (web.size, web.align) != (size.get(), align.get()) {
                return None;
            }
            (web.size, web.align) = (size.get(), align.get());
            makers.push(b);
        }
        let param = |l: &Local| (l.0 as usize) < f.params.len();
        let ok = !makers.is_empty()
            && !web.offsets.keys().any(param)
            && !(makers.iter()).any(|&b| reaches(f, b, &makers))
            && f.blocks.iter().all(|b| web.allows(b));
        ok.then_some(web)
    }

    /// The locals the returned pointers come from and lead to, by copies and constant offsets.
    fn from_returns(f: &Function) -> Option<Web> {
        let mut web = Web {
            offsets: FxHashMap::default(),
            size: 0,
            align: 0,
        };
        for b in &f.blocks {
            if let Terminator::Return(v) = &b.term {
                web.add(whole(v)?, HEADER)?;
            }
        }
        loop {
            let before = web.offsets.len();
            for s in f.blocks.iter().flat_map(|b| &b.stmts) {
                let Some((to, from, by)) = step(s) else {
                    continue;
                };
                match (web.offsets.get(&to), web.offsets.get(&from)) {
                    (Some(&o), _) => web.add(from, o - by)?,
                    (None, Some(&o)) => web.add(to, o + by)?,
                    (None, None) => {}
                }
            }
            if web.offsets.len() == before {
                return (before > 0).then_some(web);
            }
        }
    }

    fn add(&mut self, l: Local, offset: i128) -> Option<()> {
        (*self.offsets.entry(l).or_insert(offset) == offset).then_some(())
    }

    /// Does block `b` mention the pointers only as the module docs allow?
    fn allows(&self, b: &BasicBlock) -> bool {
        let mut ok = true;
        for s in &b.stmts {
            let own = match s {
                Stmt::Assign(p, _) if p.proj.is_empty() => {
                    let known = self.offsets.contains_key(&p.local);
                    // Every value of such a local is a pointer into the object.
                    ok &= !known || step(s).is_some();
                    step(s).filter(|_| known).is_some()
                }
                // The count of a new object.
                Stmt::Assign(p, Rvalue::Use(Operand::Const(Const::ONE, _)))
                    if p.proj == [Proj::Deref(Ty::U64)] =>
                {
                    self.offsets.get(&p.local) == Some(&0)
                }
                _ => false,
            };
            if !own {
                let taken = matches!(s, Stmt::Assign(_, Rvalue::AddrOf(p)) if self.has(p));
                stmt_places(s, &mut |p, _| ok &= self.part(p));
                ok &= !taken;
            }
        }
        match &b.term {
            Terminator::Return(_) => {}
            Terminator::Call {
                dest: Some(d),
                args,
                callee,
                ..
            } if self.has(d) => {
                ok &= d.proj.is_empty() && !args.iter().any(|a| self.mentions(a));
                ok &= matches!(callee, Callee::Extern(_));
            }
            t => term_places(t, &mut |p, _| ok &= self.part(p)),
        }
        ok
    }

    fn has(&self, p: &Place) -> bool {
        self.offsets.contains_key(&p.local)
    }

    fn mentions(&self, v: &Operand) -> bool {
        matches!(v, Operand::Copy(p) if self.has(p))
    }

    /// Is `p` a part of the object behind its count, or no mention of it?
    fn part(&self, p: &Place) -> bool {
        match self.offsets.get(&p.local) {
            Some(&o) => o >= HEADER && derefs(p),
            None => true,
        }
    }

    /// The type of the object: what a place at its start has, of the size of its block.
    fn object(&self, aggs: &[AggLayout], f: &Function) -> Option<Ty> {
        let mut found = None;
        let mut look = |p: &Place| {
            let (Some(&HEADER), Some(Proj::Deref(t @ Ty::Agg(a)))) =
                (self.offsets.get(&p.local), p.proj.first())
            else {
                return;
            };
            let fits = (aggs.get(a.0 as usize))
                .is_some_and(|l| i128::from(l.size) == self.size - HEADER && l.align <= 8);
            if fits {
                found = found.or(Some(*t));
            }
        };
        for b in &f.blocks {
            for s in &b.stmts {
                stmt_places(s, &mut |p, _| look(p));
            }
        }
        found
    }
}

/// `to = from` or `to = from + by`, of whole locals.
fn step(s: &Stmt) -> Option<(Local, Local, i128)> {
    let Stmt::Assign(to, rv) = s else { return None };
    let (from, by) = match rv {
        Rvalue::Use(v) => (whole(v)?, 0),
        Rvalue::Binary(BinOp::PtrAdd, v, Operand::Const(Const::Int(by), _)) => {
            (whole(v)?, by.get())
        }
        _ => return None,
    };
    to.proj.is_empty().then_some((to.local, from, by))
}

/// The local `v` is a copy of.
fn whole(v: &Operand) -> Option<Local> {
    match v {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

/// Can a block of `to` run after block `from`?
fn reaches(f: &Function, from: usize, to: &[usize]) -> bool {
    let mut seen = vec![false; f.blocks.len()];
    let mut work = vec![from];
    while let Some(b) = work.pop() {
        for s in successors(&f.blocks[b].term) {
            let s = s.0 as usize;
            if to.contains(&s) {
                return true;
            }
            if !std::mem::replace(&mut seen[s], true) {
                work.push(s);
            }
        }
    }
    false
}

fn behind(l: Local, ty: Ty) -> Place {
    Place {
        local: l,
        proj: [Proj::Deref(ty)].into(),
    }
}

fn copy(l: Local) -> Operand {
    Operand::Copy(Place::local(l))
}

fn int(v: i128, ty: Ty) -> Operand {
    Operand::Const(Const::int(v), ty)
}

/// Adds a block, its code at `at`.
fn add_block(func: &mut Function, stmts: Vec<Stmt>, term: Terminator, at: Option<SrcLoc>) {
    if !func.locs.is_empty() {
        func.locs.push(vec![at; stmts.len() + 1]);
    }
    func.blocks.push(BasicBlock { stmts, term });
}

fn new_local(func: &mut Function, ty: Ty) -> Local {
    func.locals.push(LocalDecl::new(ty, None));
    Local(func.locals.len() as u32 - 1)
}
