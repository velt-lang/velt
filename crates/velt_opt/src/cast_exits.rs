//! Return a failed assertion from a cold function. The owned interface and its
//! table would otherwise have to survive the calls that make the error and set
//! its location, even in a method that succeeds every time.
//!
//! Only take the complete exit: make the error, record the place, write the
//! result, conditionally release the interface and return. Move those blocks
//! together, including the indirect call, so a user drop runs where it did.

use crate::visit::{self, PlaceUse};
use crate::{dce, simplify_cfg, thrown_exits};
use velt_vir::vir::{
    BasicBlock, BlockId, Callee, Const, FuncId, Function, Inline, Linkage, Local, LocalDecl,
    Operand, Place, Program, Rvalue, Stmt, Terminator, Ty,
};

const NAME: &str = "_Gcast_exit";

pub(crate) fn run(p: &mut Program) -> bool {
    // Lowering prefers textTypeError in programs that already use it.
    let hook = |name| {
        let symbol = velt_vir::mangle::mangle(name);
        p.funcs
            .iter()
            .position(|f| f.symbol == symbol)
            .map(|i| FuncId(i as u32))
    };
    let assertion = hook(velt_common::std_hook!(assertion_failed));
    let text = hook(velt_common::std_hook!(text_type_error));
    if assertion.is_none() && text.is_none() {
        return false;
    }
    let Some(fill) = thrown_exits::hook(p) else {
        return false;
    };
    if p.funcs.iter().any(|f| f.symbol == NAME) {
        return false;
    }
    let id = FuncId(p.funcs.len() as u32);
    let mut helper: Option<Function> = None;
    for f in &mut p.funcs {
        if f.ret != Ty::Unit
            || f.baseline
            || !f.target.is_empty()
            || f.stops_unwind
            || f.is_poll
            || !f.inline_calls.is_empty()
        {
            continue;
        }
        let mut changed = false;
        let mut addresses = None;
        for at in 0..f.blocks.len() {
            if !matches!(f.blocks[at].term, Terminator::Call {
                callee: Callee::Func(id), unwind: None, ..
            } if Some(id) == assertion || Some(id) == text)
            {
                continue;
            }
            let Some(ids) = exit(f, at, fill) else {
                continue;
            };
            let taken = addresses.get_or_insert_with(|| address_counts(f));
            let Some((g, args)) = extract(f, &ids, taken) else {
                continue;
            };
            if let Some(first) = &helper {
                // One copy. A different layout or any other difference stays in place.
                if !same(first, &g) {
                    continue;
                }
            } else {
                helper = Some(g);
            }
            // The original empty return is still here. The call carries the
            // source location; the location passed to fillThrownAt is an argument.
            let loc = f.term_loc(at);
            f.blocks[at] = BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: Callee::Func(id),
                    args,
                    dest: None,
                    next: ids[6],
                    unwind: None,
                },
            };
            if let Some(locs) = f.locs.get_mut(at) {
                *locs = vec![loc];
            }
            changed = true;
        }
        if changed {
            simplify_cfg::run(f);
            dce::run(&p.aggs, f);
        }
    }
    if let Some(g) = helper {
        p.funcs.push(g);
        true
    } else {
        false
    }
}

fn same(a: &Function, b: &Function) -> bool {
    a.params == b.params
        && a.locals
            .iter()
            .map(|l| l.ty)
            .eq(b.locals.iter().map(|l| l.ty))
        && a.blocks.len() == b.blocks.len()
        && a.blocks
            .iter()
            .zip(&b.blocks)
            .all(|(a, b)| a.stmts == b.stmts && a.term == b.term)
}

type Exit = [BlockId; 7];

/// All edges stay inside the exit. In particular there is no unwind to cleanup
/// code in the original function, and neither branch has work after the drop.
fn exit(f: &Function, at: usize, fill: FuncId) -> Option<Exit> {
    use Terminator::*;
    let block = |id: BlockId| &f.blocks[id.0 as usize];
    let Call {
        next: tag,
        unwind: None,
        ..
    } = f.blocks[at].term
    else {
        return None;
    };
    let Branch {
        then: place,
        els: stop,
        ..
    } = block(tag).term
    else {
        return None;
    };
    let Call {
        callee: Callee::Func(loc),
        next: store,
        dest: None,
        unwind: None,
        ..
    } = block(place).term
    else {
        return None;
    };
    let Branch {
        then: release,
        els: ret,
        ..
    } = block(store).term
    else {
        return None;
    };
    let Call {
        callee: Callee::Ptr(_),
        next: done,
        dest: None,
        unwind: None,
        ..
    } = block(release).term
    else {
        return None;
    };
    if loc != fill
        || done != ret
        || !block(ret).stmts.is_empty()
        || !block(stop).stmts.is_empty()
        || !matches!(
            block(ret).term,
            Return(Operand::Const(Const::Unit, Ty::Unit))
        )
        || !matches!(block(stop).term, Unreachable)
    {
        return None;
    }
    let ids = [BlockId(at as u32), tag, place, stop, store, release, ret];
    ids.iter()
        .enumerate()
        .all(|(i, k)| !ids[..i].contains(k))
        .then_some(ids)
}

/// One scan per function, including where there are many exits.
fn address_counts(f: &Function) -> Vec<usize> {
    let mut counts = vec![0; f.locals.len()];
    for b in &f.blocks {
        for s in &b.stmts {
            if let Stmt::Assign(_, Rvalue::AddrOf(p)) = s {
                counts[p.local.0 as usize] += 1;
            }
        }
    }
    counts
}

fn read(l: Local) -> Operand {
    Operand::Copy(Place::local(l))
}

fn extract(f: &Function, ids: &Exit, taken: &[usize]) -> Option<(Function, Vec<Operand>)> {
    let start = &f.blocks[ids[0].0 as usize];
    let [Stmt::Assign(_, Rvalue::Cast(Operand::Const(Const::Static(_), Ty::Ptr), _)), Stmt::Assign(msg, Rvalue::Aggregate(_, fields)), Stmt::Assign(text_ptr, Rvalue::AddrOf(text)), tail @ ..] =
        &start.stmts[..]
    else {
        return None;
    };
    let Terminator::Call { args, dest, .. } = &start.term else {
        return None;
    };
    let [Operand::Copy(a), rest @ ..] = &args[..] else {
        return None;
    };
    if a != text_ptr
        || !text_ptr.proj.is_empty()
        || msg != text
        || !text.proj.is_empty()
        || fields.len() != 3
        || !matches!(fields[1], Operand::Const(Const::Int(_), Ty::U64))
    {
        return None;
    }
    // An ordinary result has its own slot. A single word returned directly
    // needs no slot: its local is written by the call before the tag test.
    let mut slots = vec![text.local];
    match (tail, rest, dest) {
        ([Stmt::Assign(out, Rvalue::AddrOf(result))], [Operand::Copy(b)], None)
            if b == out
                && out.proj.is_empty()
                && text_ptr != out
                && result.proj.is_empty()
                && text != result =>
        {
            slots.push(result.local)
        }
        ([], [], Some(d)) if d.proj.is_empty() && f.locals[d.local.0 as usize].ty == Ty::U64 => {}
        _ => return None,
    }
    if slots.iter().any(|l| (l.0 as usize) < f.params.len()) {
        return None;
    }
    // Walk in execution order. The skipped blocks contain no statements or
    // uses: the impossible success of the hook and the empty return.
    let mut inputs = vec![];
    let mut temps = vec![];
    let mut record = |p: &Place, how| {
        if inputs.contains(&p.local) || temps.contains(&p.local) {
            return;
        }
        if how != PlaceUse::Read && p.proj.is_empty() {
            temps.push(p.local);
        } else {
            inputs.push(p.local);
        }
    };
    for &id in ids {
        let b = &f.blocks[id.0 as usize];
        for s in &b.stmts {
            if !matches!(s, Stmt::Assign(..))
                || (id != ids[0] && matches!(s, Stmt::Assign(_, Rvalue::AddrOf(_))))
            {
                return None;
            }
            visit::stmt_places(s, &mut record);
        }
        visit::term_places(&b.term, &mut record);
    }
    if inputs.len() != 3
        || inputs.iter().any(|l| f.locals[l.0 as usize].ty != Ty::Ptr)
        || slots.iter().any(|l| !temps.contains(l))
    {
        return None;
    }
    let mut args: Vec<_> = inputs.iter().copied().map(read).collect();
    let mut g = Function::new(
        NAME.into(),
        vec![Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr],
        Ty::Unit,
        Linkage::Internal,
    );
    g.rare = true;
    g.inline = Inline::Never;
    for l in &temps {
        g.locals
            .push(LocalDecl::new(f.locals[l.0 as usize].ty, None));
    }
    let mut locals = inputs.clone();
    locals.extend(&temps);
    // The only addresses are those of the string and any result slot passed to the
    // hook here. No pointer from outside can see a moved local's storage.
    if locals
        .iter()
        .any(|l| taken[l.0 as usize] != usize::from(slots.contains(l)))
    {
        return None;
    }
    for id in ids {
        let mut b = f.blocks[id.0 as usize].clone();
        visit::successors_mut(&mut b.term, &mut |k| {
            *k = BlockId(ids.iter().position(|v| v == k).unwrap() as u32);
        });
        g.blocks.push(b);
    }
    visit::places_mut(&mut g, &mut |p| {
        let i = locals.iter().position(|v| *v == p.local).unwrap();
        p.local = Local(if i < inputs.len() { i } else { i + 3 } as u32);
    });
    let [Stmt::Assign(_, Rvalue::Cast(bytes, _)), Stmt::Assign(_, Rvalue::Aggregate(_, words)), ..] =
        &mut g.blocks[0].stmts[..]
    else {
        return None;
    };
    args.push(std::mem::replace(bytes, read(Local(3))));
    args.push(std::mem::replace(&mut words[1], read(Local(4))));
    let Terminator::Call { args: loc, .. } = &mut g.blocks[2].term else {
        return None;
    };
    if !matches!(&loc[..], [Operand::Const(Const::Static(_), Ty::Ptr)]) {
        return None;
    }
    args.push(std::mem::replace(&mut loc[0], read(Local(5))));
    Some((g, args))
}
#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::PtrCallee;

    fn example() -> Function {
        let mut f = Function::new("example".into(), vec![Ty::Ptr], Ty::Unit, Linkage::Internal);
        let go = |callee, i| Terminator::Call {
            callee,
            args: vec![],
            dest: None,
            next: BlockId(i),
            unwind: None,
        };
        let branch = |a, b| Terminator::Branch {
            cond: Operand::Const(Const::Bool(true), Ty::Bool),
            then: BlockId(a),
            els: BlockId(b),
        };
        let drop = Callee::Ptr(Box::new(PtrCallee {
            target: read(Local(0)),
            params: vec![],
            ret: Ty::Unit,
        }));
        for term in [
            go(Callee::Func(FuncId(0)), 1),
            branch(2, 3),
            go(Callee::Func(FuncId(1)), 4),
            Terminator::Unreachable,
            branch(5, 6),
            go(drop, 6),
            Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        ] {
            f.blocks.push(BasicBlock {
                stmts: vec![],
                term,
            });
        }
        f
    }

    #[test]
    fn only_a_complete_exit_moves() {
        let eligible = |f: &Function| exit(f, 0, FuncId(1)).is_some();
        let f = example();
        assert!(eligible(&f));
        assert!(exit(&f, 0, FuncId(2)).is_none());
        for i in [0, 2, 5] {
            let mut f = example();
            let Terminator::Call { unwind, .. } = &mut f.blocks[i].term else {
                unreachable!()
            };
            *unwind = Some(BlockId(3));
            assert!(!eligible(&f));
        }
        let mut cleanup = example();
        cleanup.blocks[6].stmts.push(Stmt::Assign(
            Place::local(Local(0)),
            Rvalue::Use(read(Local(0))),
        ));
        assert!(!eligible(&cleanup));
        let mut cycle = example();
        let Terminator::Call { next, .. } = &mut cycle.blocks[5].term else {
            unreachable!()
        };
        *next = BlockId(0);
        assert!(!eligible(&cycle));
    }
}
