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

#[cfg(test)]
#[path = "return_slots_tests.rs"]
mod tests;

use velt_vir::vir::{
    BlockId, Callee, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::locals::Usage;
use crate::srclocs::retain_stmts;
use crate::visit::{stmt_places, term_places, PlaceUse};

/// Hand the return slot of `func` to the calls whose result it only returns; returns whether any
/// call took it.
pub(crate) fn run(func: &mut Function) -> bool {
    let Some(ret) = return_slot(func) else {
        return false;
    };
    let usage = Usage::of(func);
    let mut changed = false;
    for b in 0..func.blocks.len() {
        let Some((next, addr)) = forwards(func, &usage, ret, b) else {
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

/// Where block `b` calls a function whose result the next block first copies to `*ret` and that
/// is all of it: the next block, and the local with the temporary's address.
fn forwards(func: &Function, usage: &Usage, ret: Local, b: usize) -> Option<(BlockId, Local)> {
    let block = &func.blocks[b];
    let Terminator::Call {
        callee: Callee::Func(_),
        args,
        dest: None,
        next,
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
    // Its one read is the copy; its address is taken once (`addr` is the call's alone).
    let t = usage.get(tmp);
    if (t.defs, t.partial_defs, t.reads) != (0, 0, 1) || addresses(func, tmp) != 1 {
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
    whole.then_some((*next, addr))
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
