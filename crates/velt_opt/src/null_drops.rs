//! Null drop entries of environments in the frame. A closure's environment begins with its drop
//! entry, null when nothing captured needs a release; dropping the closure loads the entry, tests
//! it and calls it with the environment's address. That call keeps the environment in memory
//! (`sroa` splits a local whose address is never taken), so that the null is never seen and the
//! call never goes.
//!
//! Here: an aggregate local with a pointer field that is only ever assigned null, whose address
//! is used for nothing but being passed to calls through that field's value. Such a call would
//! be the only one able to write the field through the address, and it cannot run before the
//! field is something other than null: so the field is null at every load, and the loads become
//! null. `constfold` then removes the calls.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{
    AggLayout, Callee, Const, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use crate::locals::{as_register, Usage};
use crate::timings::PassTimings;
use crate::visit::{derefs, stmt_places, term_operands, PlaceUse};
use crate::{addr_forward, constfold, dce, simplify_cfg};

/// A field of an aggregate local.
type Field = (Local, u32);

/// [`run`], the cleanup it needs and what removes the calls it decides.
pub(crate) fn run_cleaned(
    aggs: &[AggLayout],
    fold: &constfold::Program,
    func: &mut Function,
    t: &mut PassTimings,
) -> bool {
    if !may_have(func) {
        return false;
    }
    // The environment's address in copies and fields nothing reads any more.
    t.time("dce", || dce::run(aggs, func));
    if t.time("addr_forward", || addr_forward::run(aggs, func)) {
        t.time("dce", || dce::run(aggs, func));
    }
    let changed = t.time("null_drops", || run(aggs, func));
    if changed {
        t.time("constfold", || constfold::run(fold, func));
        t.time("simplify_cfg", || simplify_cfg::run(func));
        t.time("dce", || dce::run(aggs, func));
    }
    changed
}

/// Whether `func` may have an always-null entry once copies and the address's other uses are
/// cleaned up: an aggregate local whose address is taken with a null assigned to a field of it.
fn may_have(func: &Function) -> bool {
    let stmts = func.blocks.iter().flat_map(|b| &b.stmts);
    let nulled = stmts.filter_map(|s| match s {
        Stmt::Assign(dst, rv) if *rv == null() => field_of(dst),
        _ => None,
    });
    let mut nulled = nulled.peekable();
    if nulled.peek().is_none() {
        return false;
    }
    let usage = Usage::of(func);
    nulled.any(|(l, _)| usage.get(l).address_taken)
}

fn null() -> Rvalue {
    Rvalue::Use(Operand::Const(Const::Int(0), Ty::Ptr))
}

/// Replace the loads of always-null entries of `func` by null; returns whether any was.
fn run(aggs: &[AggLayout], func: &mut Function) -> bool {
    let entries = entries(aggs, func);
    if entries.is_empty() {
        return false;
    }
    let mut changed = false;
    for s in func.blocks.iter_mut().flat_map(|b| &mut b.stmts) {
        if let Stmt::Assign(_, rv @ Rvalue::Use(Operand::Copy(_))) = s {
            let Rvalue::Use(Operand::Copy(p)) = rv else {
                continue;
            };
            if field_of(p).is_some_and(|f| entries.contains(&f)) {
                *rv = null();
                changed = true;
            }
        }
    }
    changed
}

/// The field `p` names, when it is one field of a local.
fn field_of(p: &Place) -> Option<Field> {
    match p.proj[..] {
        [Proj::Field(n)] => Some((p.local, n)),
        _ => None,
    }
}

/// The fields that are null at every load of them (module doc).
fn entries(aggs: &[AggLayout], func: &Function) -> FxHashSet<Field> {
    let usage = Usage::of(func);
    let entries = called_entries(aggs, func, &usage);
    if entries.is_empty() {
        return FxHashSet::default();
    }
    let (pointers, refused) = uses(func, &usage, &entries);
    let escaped: FxHashSet<Local> = (pointers.iter())
        .filter(|(p, _)| refused.contains(p))
        .map(|(_, l)| *l)
        .collect();
    (entries.into_iter())
        .filter(|(l, _)| !refused.contains(l) && !escaped.contains(l))
        .collect()
}

/// The locals `func` calls through one pointer field of, and that field, assigned null only.
fn called_entries(aggs: &[AggLayout], func: &Function, usage: &Usage) -> FxHashMap<Local, u32> {
    let loads = loads(func, usage);
    let mut entries: FxHashMap<Local, u32> = FxHashMap::default();
    for b in &func.blocks {
        if let Some((l, n)) = called(&b.term).and_then(|c| loads.get(&c)) {
            let local = &func.locals[l.0 as usize];
            let is_ptr = match local.ty {
                Ty::Agg(id) => aggs[id.0 as usize].fields[*n as usize].0 == Ty::Ptr,
                _ => false,
            };
            let is_var = l.0 as usize >= func.params.len();
            // Calls through two fields of one environment: neither is known.
            if !is_ptr || !is_var || entries.insert(*l, *n).is_some_and(|m| m != *n) {
                entries.insert(*l, u32::MAX);
            }
        }
    }
    entries.retain(|_, n| *n != u32::MAX);
    if !entries.is_empty() {
        for s in func.blocks.iter().flat_map(|b| &b.stmts) {
            if let Stmt::Assign(dst, rv) = s {
                if let Some(entry) = entries.get(&dst.local) {
                    match dst.proj.first() {
                        Some(Proj::Field(n)) if n != entry || *rv == null() => {}
                        _ => {
                            entries.remove(&dst.local);
                        }
                    }
                }
            }
        }
    }
    entries
}

/// The registers holding an address in a candidate (of `entries`, with its entry), and the locals
/// used in a way that rules them out: candidates and registers both.
fn uses(
    func: &Function,
    usage: &Usage,
    entries: &FxHashMap<Local, u32>,
) -> (FxHashMap<Local, Local>, FxHashSet<Local>) {
    let mut pointers: FxHashMap<Local, Local> = FxHashMap::default();
    let mut refused: FxHashSet<Local> = FxHashSet::default();
    let loads = loads(func, usage);
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        if let Stmt::Assign(dst, Rvalue::AddrOf(target)) = s {
            if !derefs(target) && entries.contains_key(&target.local) {
                match as_register(usage, dst) {
                    Some(p) if usage.get(p).defs == 1 => {
                        pointers.insert(p, target.local);
                    }
                    _ => {
                        refused.insert(target.local);
                    }
                }
            }
        }
        // A register read goes elsewhere or is accessed through.
        stmt_places(s, &mut |p, use_| {
            if derefs(p) || use_ == PlaceUse::Read && p.proj.is_empty() {
                refused.insert(p.local);
            }
        });
    }
    for b in &func.blocks {
        let entry = called(&b.term).and_then(|c| loads.get(&c));
        term_operands(&b.term, &mut |op| {
            let Operand::Copy(p) = op else { return };
            let passed = entry.is_some_and(|(l, _)| pointers.get(&p.local) == Some(l));
            if derefs(p) || p.proj.is_empty() && !passed {
                refused.insert(p.local);
            }
        });
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            refused.insert(d.local);
        }
    }
    (pointers, refused)
}

/// The register a terminator calls.
fn called(t: &Terminator) -> Option<Local> {
    match t {
        Terminator::Call {
            callee:
                Callee::Ptr {
                    target: Operand::Copy(p),
                    ..
                },
            ..
        } if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

/// The registers assigned once, from a field of a local.
fn loads(func: &Function, usage: &Usage) -> FxHashMap<Local, Field> {
    let stmts = func.blocks.iter().flat_map(|b| &b.stmts);
    stmts
        .filter_map(|s| match s {
            Stmt::Assign(dst, Rvalue::Use(Operand::Copy(src))) => {
                let c = as_register(usage, dst)?;
                (usage.get(c).defs == 1).then_some((c, field_of(src)?))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests;
