//! The same for a call that may throw (`return g(x)`, where both give a `Result<T, E>`): the result comes
//! back as a tag and a payload, each way copied on its own.
//!
//! ```text
//! r = &tmp; call g(x, r) -> b              call g(x, ret) -> b
//! b: t = tmp.0; branch t != 0, e, o        b: t = (*ret).0; branch t != 0, e, o
//! o: (*ret).0 = 0; (*ret as Ok).1 =   =>   o: return
//!    (tmp as Ok).1; return
//! e: (*ret).0 = 1; (*ret as Err).1 =       e: return
//!    (tmp as Err).1; return
//! ```
//!
//! Every write to `*ret` that the call can reach must be of what the call gave: the same part of the
//! temporary (whole, or built again from its fields), or its tag, known on that way from the test. Nothing
//! writes to `*ret` before the call, and only the call leads to those writes: a block that another way shares
//! writes for that one too. Then `*ret` holds after the call what those writes would put there,
//! so they go, and what else reads the temporary reads `*ret`. What stands between the call and the
//! return (a drop, a `finally`, the place of a throw filled in) stays.
//!
//! What callers count on holds as before, on both ways: when the function returns, its slot has the tag and
//! the value or the error, all written by the callee, which has the same duty for the slot it is given; no
//! address of the slot is kept, and between the call and the return only the tag is read from it, and what
//! read the temporary before.
//!
//! A result without a value is left alone: such a function gives its error in another way.
//!
//! Where nothing does, both ways only return: [`join_returns`] makes them one, the test goes, and the call
//! is the function's last act.

#[cfg(test)]
#[path = "results_tests.rs"]
mod tests;

use rustc_hash::FxHashSet;

use velt_vir::vir::{
    AggLayout, BinOp, BlockId, Const, Function, Local, Operand, Place, Proj, ProjPath, Rvalue,
    Stmt, Terminator, Ty,
};

use crate::inline::is_result;
use crate::locals::Usage;
use crate::srclocs::retain_stmts;
use crate::visit::{places_mut, stmt_places, successors, term_places};

/// The most steps from a copy of a field back to the field.
const COPIES: usize = 4;

/// Hands `ret` to the call that ends block `b`, into `tmp` through `addr`, if its result is only returned.
pub(super) fn hand_on(
    aggs: &[AggLayout],
    func: &mut Function,
    usage: &Usage,
    ret: Local,
    (b, addr, tmp): (usize, Local, Local),
) -> bool {
    let Some(Ty::Agg(id)) = func.locals.get(tmp.0 as usize).map(|l| l.ty) else {
        return false;
    };
    let t = usage.get(tmp);
    if !is_result(aggs, id) || (t.defs, t.partial_defs) != (0, 0) {
        return false;
    }
    let after = reached(func, b);
    if after.contains(&b) || touched_before(func, ret, b) {
        return false;
    }
    let given = Given {
        aggs,
        func,
        usage,
        ret,
        tmp,
        slot: Proj::Deref(Ty::Agg(id)),
    };
    let Some(writes) = given.writes(b, &after) else {
        return false;
    };
    let past = reached_past(func, b);
    if writes.iter().any(|(at, _)| past.contains(at)) {
        return false;
    }
    let slot = given.slot.clone();
    if let Terminator::Call { args, .. } = &mut func.blocks[b].term {
        if let Some(last) = args.last_mut() {
            *last = Operand::Copy(Place::local(ret));
        }
    }
    for (at, gone) in writes {
        let mut i = 0;
        retain_stmts(func, at, |_| {
            i += 1;
            !gone.contains(&(i - 1))
        });
    }
    let made = |s: &Stmt| matches!(s, Stmt::Assign(d, _) if d.local == addr && d.proj.is_empty());
    retain_stmts(func, b, |s| !made(s));
    places_mut(func, &mut |p| {
        if p.local == tmp {
            p.local = ret;
            p.proj.edit(|steps| steps.insert(0, slot.clone()));
        }
    });
    true
}

/// A branch whose ways both only return is no branch; returns whether there was one.
pub(crate) fn join_returns(func: &mut Function) -> bool {
    let ends = |func: &Function, b: BlockId| {
        let b = &func.blocks[b.0 as usize];
        b.stmts.is_empty() && matches!(b.term, Terminator::Return(Operand::Const(Const::Unit, _)))
    };
    let mut changed = false;
    for b in 0..func.blocks.len() {
        if let Terminator::Branch { then, els, .. } = func.blocks[b].term {
            if ends(func, then) && ends(func, els) {
                func.blocks[b].term = Terminator::Goto(then);
                changed = true;
            }
        }
    }
    changed
}

/// The blocks on the ways from the end of `b`.
fn reached(func: &Function, b: usize) -> FxHashSet<usize> {
    ways(func, successors(&func.blocks[b].term), None)
}

/// The blocks a way from the function's start leads to that doesn't go through block `b`.
fn reached_past(func: &Function, b: usize) -> FxHashSet<usize> {
    ways(func, vec![BlockId(0)], Some(b))
}

/// The blocks on the ways from those in `todo`, none through block `but`.
fn ways(func: &Function, mut todo: Vec<BlockId>, but: Option<usize>) -> FxHashSet<usize> {
    let mut seen = FxHashSet::default();
    while let Some(BlockId(n)) = todo.pop() {
        if but != Some(n as usize) && seen.insert(n as usize) {
            todo.extend(successors(&func.blocks[n as usize].term));
        }
    }
    seen
}

/// Does block `b`, or one on a way to it, name `ret`?
fn touched_before(func: &Function, ret: Local, b: usize) -> bool {
    let names = |b: usize| {
        let mut named = false;
        for s in &func.blocks[b].stmts {
            stmt_places(s, &mut |p, _| named |= p.local == ret);
        }
        term_places(&func.blocks[b].term, &mut |p, _| named |= p.local == ret);
        named
    };
    (0..func.blocks.len()).any(|a| names(a) && (a == b || reached(func, a).contains(&b)))
}

/// What a call put in `tmp`, of the type of `*ret`.
struct Given<'a> {
    aggs: &'a [AggLayout],
    func: &'a Function,
    usage: &'a Usage,
    ret: Local,
    tmp: Local,
    /// The step from `ret` to what it points at.
    slot: Proj,
}

impl Given<'_> {
    /// The statements, by block, that write to `*ret` in the blocks `after` the call that ends `b`, if each
    /// writes what is there already and nothing else names `ret`.
    fn writes(&self, b: usize, after: &FxHashSet<usize>) -> Option<Vec<(usize, Vec<usize>)>> {
        let tags = self.tags(b);
        let mut out = vec![];
        let mut value = false;
        for &at in after {
            let block = &self.func.blocks[at];
            let mut gone = vec![];
            for (i, s) in block.stmts.iter().enumerate() {
                let mut named = false;
                stmt_places(s, &mut |p, _| named |= p.local == self.ret);
                if named {
                    if !self.same(s, tags[at]) {
                        return None;
                    }
                    value |= matches!(s, Stmt::Assign(d, _) if self.is_value(d));
                    gone.push(i);
                }
            }
            let mut named = false;
            term_places(&block.term, &mut |p, _| named |= p.local == self.ret);
            if named {
                return None;
            }
            if !gone.is_empty() {
                out.push((at, gone));
            }
        }
        value.then_some(out)
    }

    /// Is `d` in the value of a result, not its tag or its error?
    fn is_value(&self, d: &Place) -> bool {
        let Some(Proj::Cast(view)) = d.proj.get(1) else {
            return false;
        };
        (self.aggs.get(view.0 as usize)).is_some_and(|a| a.name.ends_with("::Ok"))
    }

    /// Does `s` write to a part of `*ret` what the call gave for it, whose tag is `tag` here?
    fn same(&self, s: &Stmt, tag: Tag) -> bool {
        let Stmt::Assign(d, value) = s else {
            return false;
        };
        let Some((first, part)) = d.proj.split_first() else {
            return false;
        };
        if d.local != self.ret || *first != self.slot {
            return false;
        }
        let is = |op: &Operand, part: &[Proj]| self.part(op, COPIES).as_deref() == Some(part);
        match value {
            Rvalue::Use(Operand::Const(Const::Int(k), _)) => {
                part == [Proj::Field(0)] && tag == Tag::Is(k.get())
            }
            Rvalue::Use(op) => is(op, part),
            Rvalue::Aggregate(id, ops) => {
                let fields = self.aggs.get(id.0 as usize).map(|a| a.fields.len());
                fields == Some(ops.len())
                    && !ops.is_empty()
                    && ops.iter().enumerate().all(|(i, op)| {
                        let field = [part, &[Proj::Field(i as u32)]].concat();
                        is(op, &field)
                    })
            }
            _ => false,
        }
    }

    /// The part of `tmp` that `op` is, read directly or through locals that only hold it.
    fn part(&self, op: &Operand, steps: usize) -> Option<ProjPath> {
        let Operand::Copy(p) = op else {
            return None;
        };
        if p.proj.iter().any(|x| matches!(x, Proj::Deref(_))) {
            return None;
        }
        if p.local == self.tmp {
            return Some(p.proj.clone());
        }
        let u = self.usage.get(p.local);
        if steps == 0 || (u.defs, u.partial_defs, u.address_taken) != (1, 0, false) {
            return None;
        }
        let from = self.def(p.local)?;
        let mut part = match from {
            Rvalue::Use(from) => self.part(from, steps - 1)?,
            _ => return None,
        };
        part.extend(p.proj.iter().cloned());
        Some(part)
    }

    /// The one value `l` is given by a statement.
    fn def(&self, l: Local) -> Option<&Rvalue> {
        let stmts = self.func.blocks.iter().flat_map(|b| &b.stmts);
        stmts.into_iter().find_map(|s| match s {
            Stmt::Assign(d, value) if d.local == l && d.proj.is_empty() => Some(value),
            _ => None,
        })
    }

    /// What the tag is known to be at the start of each block after the call that ends `b`.
    fn tags(&self, b: usize) -> Vec<Tag> {
        let mut tags = vec![Tag::Unreached; self.func.blocks.len()];
        let mut todo: Vec<(BlockId, Tag)> = (successors(&self.func.blocks[b].term).into_iter())
            .map(|n| (n, Tag::Unknown))
            .collect();
        while let Some((BlockId(n), tag)) = todo.pop() {
            let n = n as usize;
            let joined = match tags[n] {
                Tag::Unreached => tag,
                t if t == tag => continue,
                _ => Tag::Unknown,
            };
            if tags[n] == joined {
                continue;
            }
            tags[n] = joined;
            let term = &self.func.blocks[n].term;
            match self.tested(term) {
                Some((err, ok)) => todo.extend([(err, Tag::Is(1)), (ok, Tag::Is(0))]),
                None => todo.extend(successors(term).into_iter().map(|s| (s, joined))),
            }
        }
        tags
    }

    /// Where `term` goes for an error and where for a value, if it tests the tag.
    fn tested(&self, term: &Terminator) -> Option<(BlockId, BlockId)> {
        let Terminator::Branch { cond, then, els } = term else {
            return None;
        };
        let Operand::Copy(c) = cond else {
            return None;
        };
        let once = self.usage.get(c.local);
        if !c.proj.is_empty() || (once.defs, once.address_taken) != (1, false) || then == els {
            return None;
        }
        let Rvalue::Binary(op, x, Operand::Const(Const::Int(k), _)) = self.def(c.local)? else {
            return None;
        };
        if self.part(x, COPIES)?.as_slice() != [Proj::Field(0)] {
            return None;
        }
        match (op, k.get()) {
            (BinOp::Ne, 0) | (BinOp::Eq, 1) => Some((*then, *els)),
            (BinOp::Eq, 0) | (BinOp::Ne, 1) => Some((*els, *then)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    /// No way leads here from the call.
    Unreached,
    Is(i128),
    Unknown,
}
