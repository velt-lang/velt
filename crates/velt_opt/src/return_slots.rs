//! Calls whose result is only returned write it to the function's own return slot.
//!
//! A function returning an aggregate (a string, a struct) takes a pointer to its caller's slot as
//! its last param. `return g(x)` lowers to a call into a temporary and a copy of that:
//!
//! ```text
//! r = &tmp; call g(x, r) -> b        call g(x, ret) -> b
//! b: *ret = tmp; return         =>   b: return
//! ```
//!
//! LLVM keeps the temporary: `g` may write to `ret`'s memory only if nothing sees it, which it
//! cannot tell once the copy is split into words. With the slot handed on, the copy is gone and
//! the call is the function's last act, so LLVM makes it a jump where the frame allows it: a
//! function that sends its rare cases to one out of line then costs those cases nothing
//! (std's `byteSlice` and `longPiece`).
//!
//! `ret` is a return slot when it is the last param of a function that returns nothing, no other
//! pointer reaches its memory (`noalias`, vir.rs invariant 9), and the function only ever writes
//! to it: then nothing can read what the callee puts there early. The temporary must be written
//! by that call alone and read by that copy alone, so no other way leads to the copy. Lowering
//! gives every such result a temporary of its own (velt_vir `finish_call`), so the slot is never a
//! variable that has a value. A call with an unwind edge is left as it is: a frame that catches
//! may look at what the callee had written by then.
//!
//! A call that may throw gives its result as a tag and a payload: `results`. One that can't, in a function
//! that may, gives the value of the function's result, which has a place in the slot (`value_place`):
//!
//! ```text
//! r = &tmp; call g(x, r) -> b                 (*ret).0 = 0; r = &(*ret as Ok).1; call g(x, r) -> b
//! b: (*ret).0 = 0; (*ret as Ok).1 = tmp; return     =>     b: return
//! ```

#[cfg(test)]
#[path = "return_slots_tests.rs"]
mod tests;

mod results;

use velt_vir::vir::{
    AggLayout, BlockId, Callee, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::locals::Usage;
use crate::srclocs::{push_stmt, retain_stmts};
use crate::visit::{stmt_places, successors, term_places, PlaceUse};

pub(crate) use results::join_returns;

/// Hand the return slot of `func` to the calls whose result it only returns; returns whether any
/// call took it.
pub(crate) fn run(aggs: &[AggLayout], func: &mut Function) -> bool {
    let Some(ret) = return_slot(func) else {
        return false;
    };
    let mut usage = Usage::of(func);
    let mut changed = false;
    for b in 0..func.blocks.len() {
        let Some((addr, tmp)) = result_of(func, &usage, b) else {
            continue;
        };
        let Some(next) = forwards(func, &usage, ret, b, tmp) else {
            if results::hand_on(aggs, func, &usage, ret, (b, addr, tmp))
                || into_value(func, &usage, ret, b, (addr, tmp))
            {
                usage = Usage::of(func);
                changed = true;
            }
            continue;
        };
        if let Terminator::Call { args, .. } = &mut func.blocks[b].term {
            if let Some(last) = args.last_mut() {
                *last = Operand::Copy(Place::local(ret));
            }
        }
        // The copy, and the pointer to the temporary, which nothing reads any more.
        let mut first = true;
        retain_stmts(func, next.0 as usize, |_| !std::mem::take(&mut first));
        retain_stmts(
            func,
            b,
            |s| !matches!(s, Stmt::Assign(d, _) if d.local == addr && d.proj.is_empty()),
        );
        changed = true;
    }
    changed
}

/// The param that points to `func`'s return slot (the module doc), if it only writes to it.
fn return_slot(func: &Function) -> Option<Local> {
    let last = func.params.len().checked_sub(1)?;
    let attrs = func.param_attr(last);
    let slot =
        func.ret == Ty::Unit && func.params[last] == Ty::Ptr && attrs.noalias && !attrs.readonly;
    if !slot {
        return None;
    }
    let ret = Local(last as u32);
    let mut writes_only = true;
    let mut see = |p: &Place, use_: PlaceUse| {
        let writes = matches!(use_, PlaceUse::Write)
            && matches!(p.proj.first(), Some(Proj::Deref(_)))
            && p.proj[1..].iter().all(|x| !matches!(x, Proj::Deref(_)));
        writes_only &= p.local != ret || writes;
    };
    for b in &func.blocks {
        for s in &b.stmts {
            stmt_places(s, &mut see);
        }
        term_places(&b.term, &mut see);
    }
    writes_only.then_some(ret)
}

/// Where block `b` ends in a call of a function that writes its result to a temporary of its own: the
/// local with the temporary's address, and the temporary.
fn result_of(func: &Function, usage: &Usage, b: usize) -> Option<(Local, Local)> {
    let block = &func.blocks[b];
    let Terminator::Call {
        callee: Callee::Func(_),
        args,
        dest: None,
        next: _,
        unwind: None,
    } = &block.term
    else {
        return None;
    };
    let Some(Operand::Copy(arg)) = args.last() else {
        return None;
    };
    let addr = arg.local;
    let a = usage.get(addr);
    if !arg.proj.is_empty()
        || (a.defs, a.partial_defs, a.reads, a.address_taken) != (1, 0, 1, false)
    {
        return None;
    }
    let tmp = block.stmts.iter().find_map(|s| match s {
        Stmt::Assign(d, Rvalue::AddrOf(t))
            if d.local == addr && d.proj.is_empty() && t.proj.is_empty() =>
        {
            Some(t.local)
        }
        _ => None,
    })?;
    // Its address is taken once (`addr` is the call's alone).
    (addresses(func, tmp) == 1).then_some((addr, tmp))
}

/// The block after the call that ends `b`, if it first copies the call's result in `tmp` to `*ret` and
/// that is all of it.
fn forwards(func: &Function, usage: &Usage, ret: Local, b: usize, tmp: Local) -> Option<BlockId> {
    let next = successors(&func.blocks[b].term).first().copied()?;
    // Its one read is the copy.
    let t = usage.get(tmp);
    if (t.defs, t.partial_defs, t.reads) != (0, 0, 1) {
        return None;
    }
    let Some(Stmt::Assign(d, Rvalue::Use(Operand::Copy(s)))) =
        func.blocks.get(next.0 as usize)?.stmts.first()
    else {
        return None;
    };
    let Ty::Agg(id) = func.locals.get(tmp.0 as usize)?.ty else {
        return None;
    };
    let whole = d.local == ret
        && d.proj == [Proj::Deref(Ty::Agg(id))]
        && s.local == tmp
        && s.proj.is_empty();
    whole.then_some(next)
}

/// Has the call that ends `b` write its result, in `tmp` through `addr`, to the part of `*ret` it is
/// copied to first in the next block, beside a constant for the tag; returns whether it is.
fn into_value(
    func: &mut Function,
    usage: &Usage,
    ret: Local,
    b: usize,
    (addr, tmp): (Local, Local),
) -> bool {
    let t = usage.get(tmp);
    let Some(&BlockId(next)) = successors(&func.blocks[b].term).first() else {
        return false;
    };
    let next = next as usize;
    if (t.defs, t.partial_defs, t.reads) != (0, 0, 1) || next == b {
        return false;
    }
    let is_tag =
        |p: &Place| p.local == ret && matches!(p.proj[..], [Proj::Deref(_), Proj::Field(0)]);
    // A field of a variant, after its tag: the two share no byte.
    let is_value = |p: &Place| {
        let part = p.proj.get(..3);
        p.local == ret
            && matches!(part, Some([Proj::Deref(_), Proj::Cast(_), Proj::Field(i)]) if *i > 0)
    };
    let (mut tag, mut place) = (None, None);
    for s in func.blocks[next].stmts.iter().take(2) {
        match s {
            Stmt::Assign(d, Rvalue::Use(Operand::Const(..))) if is_tag(d) => {
                tag = Some(s.clone());
            }
            Stmt::Assign(d, Rvalue::Use(Operand::Copy(s)))
                if is_value(d) && s.local == tmp && s.proj.is_empty() =>
            {
                place = Some(d.clone());
            }
            _ => return false,
        }
    }
    let (Some(tag), Some(place)) = (tag, place) else {
        return false;
    };
    let mut first = 0;
    retain_stmts(func, next, |_| {
        first += 1;
        first > 2
    });
    for s in &mut func.blocks[b].stmts {
        if let Stmt::Assign(d, Rvalue::AddrOf(p)) = s {
            if d.local == addr && d.proj.is_empty() {
                *p = place.clone();
            }
        }
    }
    push_stmt(func, b, tag, None);
    true
}

/// How often the address of `l`, or of a part of it, is taken.
fn addresses(func: &Function, l: Local) -> usize {
    let mut n = 0;
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        stmt_places(s, &mut |p: &Place, use_: PlaceUse| {
            n += usize::from(p.local == l && matches!(use_, PlaceUse::AddrOf));
        });
    }
    n
}
