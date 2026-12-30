//! A function that returns nothing but may throw gives its error back in a register
//! (`error_returns`, #7066).
//!
//! Lowering returns a `Result<(), E>` through memory: the caller hands over the address of a slot
//! (`ret.out`), the callee sets the tag in it and, for an error, the error, and the caller reads
//! them back. Where the error is one pointer (an `Error`) the pointer says all of it, null for
//! none, so the function returns that and has no slot. A call then writes nothing where nothing is
//! thrown, and a call on a cold way of a loop (an index into an array that may be a view asks
//! std's `arrayViewSyncAt` there) no longer takes a register on the hot one: Cranelift moves the
//! address of a stack slot out of every loop.
//!
//! It comes back as a number (`u64`), not a `ptr`: a pointer a call returns may point into what the
//! call was given, for all the passes and Cranelift's slot planner know, which would tie the
//! arguments' slots to the error. An error is an object on the heap.
//!
//! A function qualifies when all its calls are known (internal, its address not taken, called by
//! no name from outside) and it only writes the tag and the error through `ret.out`. Not one marked
//! `@noInline`: a release build may link its code from std's cache, compiled for another program
//! (veltc `std_cache/no_inline.rs`). Its calls write the slot themselves from what comes back, which
//! the passes after this one take apart.
//!
//! Before the inliner's first round, so that what it copies has the shape already.

#[cfg(test)]
mod tests;

use velt_vir::vir::{
    AggId, BasicBlock, BinOp, BlockId, Callee, Const, Function, Inline, Linkage, Local, LocalDecl,
    Operand, Place, Program, Proj, Rvalue, Stmt, Terminator, Ty,
};

use rustc_hash::FxHashMap;

use crate::callgraph::CallGraph;
use crate::srclocs::rewrite_stmts;
use crate::visit::{stmt_places, term_operands};

/// How lowering names the parameter that takes a function's result, and the aggregates that hold a
/// throwing function's (`Result<T, E>`; a program's own types are named with their module's path).
const OUT: &str = "ret.out";
const RESULT: &str = "Result<";

/// How this pass names the local a function returns its error in, and those a caller takes one in
/// and tests it by: the inliner knows an error's ways out by them (`inline/error_exits.rs`).
pub(crate) const RETURNED: &str = "ret.error";
pub(crate) const TAKEN: &str = "call.error";
pub(crate) const FAILED: &str = "call.failed";

/// What comes back where nothing was thrown.
const NONE: Operand = Operand::Const(Const::ZERO, Ty::U64);

/// The layout of a result this pass knows: the aggregate with the tag, and its view as an error.
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    result: AggId,
    error: AggId,
}

/// Returns whether any function changed.
pub(crate) fn run(program: &mut Program) -> bool {
    let address_taken = CallGraph::of(program).address_taken;
    let shapes: Vec<Option<Shape>> = (program.funcs.iter().zip(address_taken))
        .map(|(f, taken)| shape(program, f).filter(|_| !taken))
        .collect();
    if shapes.iter().all(Option::is_none) {
        return false;
    }
    for (f, shape) in program.funcs.iter_mut().zip(&shapes) {
        if shape.is_some() {
            return_error(f);
        }
    }
    for (f, shape) in program.funcs.iter_mut().zip(&shapes) {
        take_errors(f, &shapes);
        if shape.is_some() {
            hand_on(f);
        }
    }
    true
}

/// `f`'s result if `f` qualifies (its address aside).
fn shape(program: &Program, f: &Function) -> Option<Shape> {
    let plain = f.linkage == Linkage::Internal
        && f.inline != Inline::Never
        && !(f.is_poll || f.stops_unwind || f.called_by_name)
        && f.c_abi.is_none()
        && f.ret == Ty::Unit
        && !f.blocks.is_empty();
    let out = Local(f.params.len().checked_sub(1)? as u32);
    let named = f.locals[out.0 as usize].name.as_deref() == Some(OUT);
    if !plain || !named || *f.params.last()? != Ty::Ptr {
        return None;
    }
    let mut found: Option<Shape> = None;
    let mut tags: Option<AggId> = None;
    for b in &f.blocks {
        for s in &b.stmts {
            match write(s, out) {
                Some(Write::Tag(result, _)) if tags.is_none_or(|t| t == result) => {
                    tags = Some(result);
                }
                Some(Write::Error(shape, _)) if found.is_none_or(|s| s == shape) => {
                    found = Some(shape);
                }
                Some(_) => return None,
                None if mentions(s, out) => return None,
                None => {}
            }
        }
        let in_term = match &b.term {
            Terminator::Call {
                callee, args, dest, ..
            } => {
                let through = matches!(callee, Callee::Ptr(p) if reads(&p.target, out));
                through
                    || args.iter().any(|a| reads(a, out))
                    || dest.as_ref().is_some_and(|d| d.local == out)
            }
            Terminator::Branch { cond, .. } => reads(cond, out),
            Terminator::Switch { value, .. } => reads(value, out),
            Terminator::Return(o) => reads(o, out),
            Terminator::Goto(_) | Terminator::Unreachable => false,
        };
        if in_term {
            return None;
        }
    }
    let shape = found.filter(|s| tags == Some(s.result))?;
    let agg = |a: AggId| program.aggs.get(a.0 as usize);
    let (result, error) = (agg(shape.result)?, agg(shape.error)?);
    let one_pointer = matches!(error.fields[..], [(Ty::U8, 0), (Ty::Ptr, _)]);
    // `Result<(), E>` has no value: the view of it without an error is the tag alone, which no
    // statement here names.
    let known = never_null(&result.name) && one_pointer && sets_both(f, out);
    known.then_some(shape)
}

/// Whether the error of the result named `result` is a class's object, which is never at null: its
/// type is a name alone (no `Option<…>`, no `Ptr<…>`, no union), so null is free to say "none".
fn never_null(result: &str) -> bool {
    let error = (result.strip_prefix(RESULT))
        .and_then(|r| r.strip_suffix('>'))
        .and_then(|r| r.split_once(", "));
    error.is_some_and(|(_, e)| {
        let of_name = |c: char| c.is_alphanumeric() || "_$:/.@-#".contains(c);
        !e.is_empty() && e.chars().all(of_name)
    })
}

/// Whether each block of `f` that sets the tag to an error sets the error too.
fn sets_both(f: &Function, out: Local) -> bool {
    f.blocks.iter().all(|b| {
        let writes = || b.stmts.iter().filter_map(|s| write(s, out));
        let failed = writes().any(|w| matches!(w, Write::Tag(_, t) if t != 0));
        let error = writes().any(|w| matches!(w, Write::Error(..)));
        failed == error
    })
}

/// What a statement writes through `ret.out`.
enum Write<'s> {
    Tag(AggId, i128),
    Error(Shape, &'s Operand),
}

fn write(s: &Stmt, out: Local) -> Option<Write<'_>> {
    let Stmt::Assign(to, Rvalue::Use(value)) = s else {
        return None;
    };
    if to.local != out || reads(value, out) {
        return None;
    }
    match (&to.proj[..], value) {
        ([Proj::Deref(Ty::Agg(r)), Proj::Field(0)], Operand::Const(Const::Int(tag), _)) => {
            Some(Write::Tag(*r, tag.get()))
        }
        ([Proj::Deref(Ty::Agg(result)), Proj::Cast(error), Proj::Field(1)], _) => {
            let (result, error) = (*result, *error);
            Some(Write::Error(Shape { result, error }, value))
        }
        _ => None,
    }
}

fn reads(o: &Operand, l: Local) -> bool {
    matches!(o, Operand::Copy(p) if p.local == l)
}

/// Whether `s` names `l` anywhere.
fn mentions(s: &Stmt, l: Local) -> bool {
    let mut found = false;
    stmt_places(s, &mut |p, _| found |= p.local == l);
    found
}

/// `f`, which wrote its error through `ret.out`, returns it.
fn return_error(f: &mut Function) {
    let out = Local(f.params.len() as u32 - 1);
    let error = Local(f.locals.len() as u32);
    f.locals
        .push(LocalDecl::new(Ty::U64, Some(RETURNED.into())));
    f.locals[out.0 as usize].name = None;
    f.params.pop();
    f.param_attrs.truncate(f.params.len());
    f.ret = Ty::U64;
    for b in &mut f.blocks {
        for s in &mut b.stmts {
            let value = match write(s, out) {
                Some(Write::Tag(_, 0)) => Rvalue::Use(NONE),
                Some(Write::Tag(..)) => {
                    *s = Stmt::Nop;
                    continue;
                }
                Some(Write::Error(_, value)) => Rvalue::Cast(value.clone(), Ty::U64),
                None => continue,
            };
            *s = Stmt::Assign(Place::local(error), value);
        }
        if let Terminator::Return(o) = &mut b.term {
            *o = Operand::Copy(Place::local(error));
        }
    }
}

/// Where `f`, which returns its error, only hands a callee's on (`if (e) return e; return null;`),
/// it returns what came back, untested.
fn hand_on(f: &mut Function) {
    // Whether block `b` does nothing but return `e`, or [`NONE`].
    let returns = |f: &Function, b: BlockId, e: Option<Local>| {
        let b = &f.blocks[b.0 as usize];
        let mut holds: Vec<Local> = e.into_iter().collect();
        for s in b.stmts.iter().filter(|s| !matches!(s, Stmt::Nop)) {
            let Stmt::Assign(to, v) = s else {
                return false;
            };
            let same = match v {
                Rvalue::Use(Operand::Copy(p)) | Rvalue::Cast(Operand::Copy(p), _) => {
                    p.proj.is_empty() && holds.contains(&p.local)
                }
                Rvalue::Use(o) => e.is_none() && *o == NONE,
                _ => false,
            };
            if !same || !to.proj.is_empty() {
                return false;
            }
            holds.push(to.local);
        }
        matches!(&b.term, Terminator::Return(Operand::Copy(r))
            if r.proj.is_empty() && holds.contains(&r.local))
    };
    for bi in 0..f.blocks.len() {
        let Terminator::Branch {
            cond: Operand::Copy(cond),
            then,
            els,
        } = &f.blocks[bi].term
        else {
            continue;
        };
        let (cond, then, els) = (cond.clone(), *then, *els);
        // `failed = e != null; … cond = failed`. (Lowering writes each of these once; what is
        // written again says nothing of the error any more.)
        let mut tested: Vec<(Local, Local)> = vec![];
        for s in &f.blocks[bi].stmts {
            if let Stmt::Assign(to, _) = s {
                tested.retain(|&(t, e)| t != to.local && e != to.local);
            }
            match s {
                Stmt::Assign(to, Rvalue::Binary(BinOp::Ne, Operand::Copy(e), n))
                    if to.proj.is_empty() && e.proj.is_empty() && *n == NONE =>
                {
                    tested.push((to.local, e.local));
                }
                Stmt::Assign(to, Rvalue::Use(Operand::Copy(p)))
                    if to.proj.is_empty() && p.proj.is_empty() =>
                {
                    if let Some(&(_, e)) = tested.iter().find(|(t, _)| *t == p.local) {
                        tested.push((to.local, e));
                    }
                }
                _ => {}
            }
        }
        let e = tested
            .iter()
            .find(|(t, _)| *t == cond.local && cond.proj.is_empty());
        let Some(&(_, e)) = e else {
            continue;
        };
        if returns(f, then, Some(e)) && returns(f, els, None) {
            f.blocks[bi].term = Terminator::Goto(then);
        }
    }
}

/// `f`'s calls of the functions with a shape take the error that comes back.
fn take_errors(f: &mut Function, shapes: &[Option<Shape>]) {
    let calls: Vec<(usize, Shape)> = (f.blocks.iter().enumerate())
        .filter_map(|(bi, b)| match &b.term {
            Terminator::Call {
                callee: Callee::Func(g),
                ..
            } => Some((bi, (*shapes.get(g.0 as usize)?)?)),
            _ => None,
        })
        .collect();
    if calls.is_empty() {
        return;
    }
    let slots = Slots::of(f);
    // Per slot that nothing else uses, the error that stands for it and what it is tested by.
    let mut gone: FxHashMap<Local, (Local, Local)> = FxHashMap::default();
    for (bi, shape) in calls {
        let error = push_local(f, Ty::U64, Some(TAKEN));
        let failed = push_local(f, Ty::Bool, Some(FAILED));
        let taken = BlockId(f.blocks.len() as u32);
        let Terminator::Call {
            args, dest, next, ..
        } = &mut f.blocks[bi].term
        else {
            continue;
        };
        let slot = (args.pop()).expect("ICE: a call without the slot of its result");
        *dest = Some(Place::local(error));
        if let Some(l) = slots.only_for(&slot, shape) {
            gone.insert(l, (error, failed));
            continue;
        }
        let after = std::mem::replace(next, taken);
        // The slot's address in a local: it may be a part of something.
        let at = push_local(f, Ty::Ptr, None);
        let part = |proj: Vec<Proj>| Place {
            local: at,
            proj: proj.into(),
        };
        let whole = Proj::Deref(Ty::Agg(shape.result));
        let stmts = vec![
            test(failed, error),
            Stmt::Assign(Place::local(at), Rvalue::Use(slot)),
            Stmt::Assign(
                part(vec![whole.clone(), Proj::Field(0)]),
                Rvalue::Cast(Operand::Copy(Place::local(failed)), Ty::U8),
            ),
            Stmt::Assign(
                part(vec![whole, Proj::Cast(shape.error), Proj::Field(1)]),
                Rvalue::Cast(Operand::Copy(Place::local(error)), Ty::Ptr),
            ),
        ];
        if !f.locs.is_empty() {
            f.locs.push(vec![None; stmts.len() + 1]);
        }
        f.blocks.push(BasicBlock {
            stmts,
            term: Terminator::Goto(after),
        });
    }
    if !gone.is_empty() {
        read_errors(f, &gone);
    }
}

/// `failed = error != null`.
fn test(failed: Local, error: Local) -> Stmt {
    let error = Operand::Copy(Place::local(error));
    Stmt::Assign(Place::local(failed), Rvalue::Binary(BinOp::Ne, error, NONE))
}

fn push_local(f: &mut Function, ty: Ty, name: Option<&str>) -> Local {
    f.locals.push(LocalDecl::new(ty, name.map(String::from)));
    Local(f.locals.len() as u32 - 1)
}

/// The reads of the slots `gone` are of the errors that stand for them; their addresses are taken
/// no more.
fn read_errors(f: &mut Function, gone: &FxHashMap<Local, (Local, Local)>) {
    for bi in 0..f.blocks.len() {
        let named = |s: &Stmt| {
            matches!(s, Stmt::Assign(
                _,
                Rvalue::Use(Operand::Copy(p)) | Rvalue::Cast(Operand::Copy(p), _) | Rvalue::AddrOf(p),
            ) if gone.contains_key(&p.local))
        };
        if !f.blocks[bi].stmts.iter().any(named) {
            continue;
        }
        // The local that holds the tag read last, and what says the same.
        let mut tag: Option<(Local, Local)> = None;
        rewrite_stmts(f, bi, |s, out| {
            let before = tag;
            if let Stmt::Assign(to, _) = &s {
                // Written again, it holds the tag no more.
                tag = tag.filter(|&(t, _)| t != to.local);
            }
            match &s {
                Stmt::Assign(_, Rvalue::AddrOf(p)) if gone.contains_key(&p.local) => {}
                Stmt::Assign(to, Rvalue::Use(Operand::Copy(p))) if gone.contains_key(&p.local) => {
                    let (error, failed) = gone[&p.local];
                    let value = match p.proj[..] {
                        [Proj::Field(_)] => {
                            out.push(test(failed, error));
                            tag = to.proj.is_empty().then_some((to.local, failed));
                            Rvalue::Cast(Operand::Copy(Place::local(failed)), Ty::U8)
                        }
                        _ => Rvalue::Cast(Operand::Copy(Place::local(error)), Ty::Ptr),
                    };
                    out.push(Stmt::Assign(to.clone(), value));
                }
                Stmt::Assign(to, Rvalue::Cast(Operand::Copy(p), _))
                    if gone.contains_key(&p.local) =>
                {
                    let (error, failed) = gone[&p.local];
                    let value = match p.proj[..] {
                        [Proj::Field(_)] => {
                            out.push(test(failed, error));
                            Rvalue::Cast(Operand::Copy(Place::local(failed)), Ty::U64)
                        }
                        _ => Rvalue::Use(Operand::Copy(Place::local(error))),
                    };
                    out.push(Stmt::Assign(to.clone(), value));
                }
                Stmt::Assign(
                    to,
                    Rvalue::Binary(BinOp::Ne, Operand::Copy(p), Operand::Const(c, _)),
                ) if p.proj.is_empty()
                    && before.is_some_and(|(t, _)| t == p.local)
                    && *c == Const::int(0) =>
                {
                    let failed = before.map_or(p.local, |(_, failed)| failed);
                    let value = Rvalue::Use(Operand::Copy(Place::local(failed)));
                    out.push(Stmt::Assign(to.clone(), value));
                }
                _ => out.push(s),
            }
        });
    }
}

/// The locals of a function whose address goes to one call and that are only read otherwise: the
/// slots lowering makes, one a call.
struct Slots {
    /// Per local holding an address, the local it is of, while nothing else is assigned to it.
    of: Vec<Option<Local>>,
    /// Per local, how often its value is used.
    uses: Vec<u32>,
    /// Per local, how often its address is taken.
    addressed: Vec<u32>,
    /// Per local, whether it is written, or read other than its tag or the error.
    other: Vec<bool>,
    /// Per local, the views its error is read through.
    views: Vec<Option<AggId>>,
}

impl Slots {
    fn of(f: &Function) -> Slots {
        let n = f.locals.len();
        let mut s = Slots {
            of: vec![None; n],
            uses: vec![0; n],
            addressed: vec![0; n],
            other: vec![false; n],
            views: vec![None; n],
        };
        let mut assigned = vec![0u32; n];
        for b in &f.blocks {
            for stmt in &b.stmts {
                match stmt {
                    Stmt::Assign(to, Rvalue::AddrOf(of))
                        if to.proj.is_empty() && of.proj.is_empty() =>
                    {
                        let l = to.local.0 as usize;
                        assigned[l] += 1;
                        s.of[l] = Some(of.local);
                        s.addressed[of.local.0 as usize] += 1;
                        s.other[l] = true;
                    }
                    // (The cast: `f`'s own error as it returns it, `return_error`.)
                    Stmt::Assign(
                        to,
                        Rvalue::Use(Operand::Copy(from))
                        | Rvalue::Cast(Operand::Copy(from), Ty::U64),
                    ) => {
                        s.written(to, &mut assigned);
                        s.read(from);
                    }
                    _ => {
                        if let Stmt::Assign(to, _) = stmt {
                            assigned[to.local.0 as usize] += 1;
                        }
                        stmt_places(stmt, &mut |p, _| s.any(p));
                    }
                }
            }
            if let Terminator::Call { dest: Some(d), .. } = &b.term {
                s.written(d, &mut assigned);
            }
            term_operands(&b.term, &mut |o| {
                if let Operand::Copy(p) = o {
                    s.any(p);
                }
            });
        }
        for (l, times) in assigned.iter().enumerate() {
            if *times != 1 || l < f.params.len() {
                s.of[l] = None;
            }
        }
        s
    }

    fn written(&mut self, to: &Place, assigned: &mut [u32]) {
        assigned[to.local.0 as usize] += 1;
        self.any(to);
    }

    fn any(&mut self, p: &Place) {
        self.uses[p.local.0 as usize] += 1;
        self.other[p.local.0 as usize] = true;
    }

    fn read(&mut self, from: &Place) {
        let l = from.local.0 as usize;
        self.uses[l] += 1;
        match from.proj[..] {
            [Proj::Field(0)] => {}
            [Proj::Cast(view), Proj::Field(1)] if self.views[l].is_none_or(|v| v == view) => {
                self.views[l] = Some(view);
            }
            _ => self.other[l] = true,
        }
    }

    /// The local whose address `slot`, a call's last argument, is, if it is there for that call
    /// alone.
    fn only_for(&self, slot: &Operand, shape: Shape) -> Option<Local> {
        let Operand::Copy(at) = slot else {
            return None;
        };
        let a = at.local.0 as usize;
        let l = self.of[a].filter(|_| at.proj.is_empty() && self.uses[a] == 1)?;
        let i = l.0 as usize;
        let mine = self.views[i].is_none_or(|v| v == shape.error);
        (self.addressed[i] == 1 && !self.other[i] && mine).then_some(l)
    }
}
