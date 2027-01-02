//! A struct put together from every field of one that nothing changes is copied whole.
//!
//! std's `strClone` reads the words of the string it copies one by one, as it tests one of them,
//! and builds the copy from the three. Its caller then copies the result to where it belongs with
//! wider moves than it was stored with, which a CPU can't serve from the stores still on their way
//! to memory: each copy of a string waited for the one before (`Object.keys` of a record took 1.7
//! times as long as with stores of the same width). A copy of the whole struct is stored as it is
//! read later.
//!
//! The fields may be read anywhere before: only the pointee of a `frozen` param counts (vir.rs
//! invariant 9), which stays as it is during the call.

#[cfg(test)]
#[path = "whole_copies_tests.rs"]
mod tests;

use velt_vir::vir::{AggId, AggLayout, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Ty};

use crate::locals::Usage;

/// A field read: of the pointee of a param, seen as an aggregate.
type Field = (Local, AggId, u32);

/// Copies whole what `func` builds from the fields of a frozen param; whether anything changed.
pub(crate) fn run(aggs: &[AggLayout], func: &mut Function) -> bool {
    let frozen = |i: usize| {
        let a = func.param_attr(i);
        func.params[i] == Ty::Ptr && a.frozen && a.dereferenceable > 0
    };
    if !(0..func.params.len()).any(frozen) {
        return false;
    }
    let usage = Usage::of(func);
    let once = |l: Local| {
        let u = usage.get(l);
        u.defs == 1 && u.partial_defs == 0 && !u.address_taken
    };
    let field = |p: &Place| -> Option<Field> {
        let i = p.local.0 as usize;
        let [Proj::Deref(Ty::Agg(a)), Proj::Field(k)] = p.proj[..] else {
            return None;
        };
        let size = u64::from(aggs.get(a.0 as usize)?.size);
        let whole = i < func.params.len()
            && frozen(i)
            && once(p.local)
            && size <= func.param_attr(i).dereferenceable;
        whole.then_some((p.local, a, k))
    };
    // What each local holds that is given one value: a field.
    let mut held: Vec<Option<Field>> = vec![None; func.locals.len()];
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        if let Stmt::Assign(to, Rvalue::Use(Operand::Copy(from))) = s {
            if to.proj.is_empty() && once(to.local) {
                held[to.local.0 as usize] = field(from);
            }
        }
    }
    let copied = |id: AggId, ops: &[Operand]| -> Option<Place> {
        let fields = &aggs.get(id.0 as usize)?.fields;
        let read = |v: &Operand| match v {
            Operand::Copy(p) if p.proj.is_empty() => held[p.local.0 as usize],
            Operand::Copy(p) => field(p),
            _ => None,
        };
        let (local, a, _) = read(ops.first()?)?;
        let all = a == id
            && ops.len() == fields.len()
            && (ops.iter().enumerate()).all(|(k, v)| read(v) == Some((local, id, k as u32)));
        all.then(|| Place {
            local,
            proj: [Proj::Deref(Ty::Agg(id))].into(),
        })
    };
    let mut found = vec![];
    for (b, block) in func.blocks.iter().enumerate() {
        for (i, s) in block.stmts.iter().enumerate() {
            if let Stmt::Assign(_, Rvalue::Aggregate(id, ops)) = s {
                found.extend(copied(*id, ops).map(|p| (b, i, p)));
            }
        }
    }
    let changed = !found.is_empty();
    for (b, i, from) in found {
        if let Stmt::Assign(_, rv) = &mut func.blocks[b].stmts[i] {
            *rv = Rvalue::Use(Operand::Copy(from));
        }
    }
    changed
}
