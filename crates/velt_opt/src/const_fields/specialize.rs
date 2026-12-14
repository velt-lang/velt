//! Function specialization on constant closure arguments.
//!
//! When a call passes a pointer to an aggregate whose code field is a known function (a
//! closure `{ code, env }`) to a read-only param, the callee is cloned with that param's
//! known fields substituted, and the call is redirected to the clone. Inside the clone the
//! indirect calls through the param become direct (constfold) and then inlinable — what
//! Rust gets by monomorphizing over closure types. Calls in the clone that pass the param on
//! to other read-only params are specialized the same way, so recursive helpers
//! (`introsort` → `introsort`, `partition`, …) form a specialized family.
//!
//! Clones are memoized by (function, param, known fields) for the whole optimization run,
//! so later rounds reuse them instead of cloning clones.

use velt_vir::vir::{
    Callee, Const, FuncId, Linkage, Local, Operand, Program, StaticData, Terminator,
};

use super::fields::{rewrite, Facts, Known};
use super::readonly::{is_bare, ReadOnly};
use crate::inline::cost;

/// Callees bigger than this are not cloned (keeps code growth bounded).
const MAX_CLONE_COST: u64 = 6_000;
/// Clones made per optimization run at most.
const MAX_CLONES: usize = 64;

/// Clones made so far in this optimization run.
#[derive(Default)]
pub(crate) struct Specializations {
    /// (original, param, fields) → clone.
    made: Vec<(FuncId, usize, Known, FuncId)>,
    /// Clone → the (param, fields) substitutions it already has.
    applied: Vec<(FuncId, usize, Known)>,
}

impl Specializations {
    /// Redirect calls in `caller` that pass a pointer with known code to read-only params;
    /// returns whether any call changed.
    pub fn redirect_calls(
        &mut self,
        program: &mut Program,
        ro: &ReadOnly,
        caller: FuncId,
        facts: &Facts,
    ) -> bool {
        let mut pending = Vec::new();
        let changed = self.redirect_in(program, ro, caller, facts, &mut pending);
        while let Some(clone) = pending.pop() {
            // Every substitution the clone has, not only its newest one: a clone of a clone
            // (`sort(cmp, neg)`) passes both closures on to its recursive calls.
            let facts = Facts {
                pointers: self
                    .applied
                    .iter()
                    .filter(|(f, ..)| *f == clone)
                    .map(|(_, p, k)| (Local(*p as u32), k.clone()))
                    .collect(),
                ..Facts::default()
            };
            self.redirect_in(program, ro, clone, &facts, &mut pending);
        }
        changed
    }

    fn redirect_in(
        &mut self,
        program: &mut Program,
        ro: &ReadOnly,
        caller: FuncId,
        facts: &Facts,
        pending: &mut Vec<FuncId>,
    ) -> bool {
        let mut changed = false;
        for bi in 0..program.funcs[caller.0 as usize].blocks.len() {
            let term = &program.funcs[caller.0 as usize].blocks[bi].term;
            let Some((mut callee, candidates)) = specializable(term, ro, facts) else {
                continue;
            };
            // Every known closure argument in turn (`sort(cmp, neg)` passes two): each clone
            // specializes one more param of the previous one.
            for (param, known) in candidates {
                let Some(clone) = self.clone_for(program, callee, param, known, pending) else {
                    continue;
                };
                if clone != callee {
                    callee = clone;
                    let term = &mut program.funcs[caller.0 as usize].blocks[bi].term;
                    if let Terminator::Call { callee, .. } = term {
                        *callee = Callee::Func(clone);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// The function to call instead of `func` when param `param` points to `known`.
    fn clone_for(
        &mut self,
        program: &mut Program,
        func: FuncId,
        param: usize,
        known: Known,
        pending: &mut Vec<FuncId>,
    ) -> Option<FuncId> {
        if self
            .applied
            .iter()
            .any(|(f, p, k)| *f == func && *p == param && *k == known)
        {
            return Some(func);
        }
        if let Some(&(.., clone)) = self
            .made
            .iter()
            .find(|(f, p, k, _)| *f == func && *p == param && *k == known)
        {
            return Some(clone);
        }
        let original = program.funcs.get(func.0 as usize)?;
        // A declaration has no body to specialize (an `Import`, vir.rs invariant 11).
        if original.blocks.is_empty() {
            return None;
        }
        if self.made.len() >= MAX_CLONES || cost(original) > MAX_CLONE_COST {
            return None;
        }
        let symbol = clone_symbol(program, &original.symbol, param, &known);
        let mut body = original.clone();
        body.symbol = symbol;
        body.linkage = Linkage::Internal;
        let facts = Facts {
            pointers: [(Local(param as u32), known.clone())].into_iter().collect(),
            ..Facts::default()
        };
        rewrite(&mut body, &facts);
        let clone = FuncId(program.funcs.len() as u32);
        program.funcs.push(body);
        let inherited: Vec<(usize, Known)> = self
            .applied
            .iter()
            .filter(|(f, ..)| *f == func)
            .map(|(_, p, k)| (*p, k.clone()))
            .collect();
        for (p, k) in inherited {
            self.applied.push((clone, p, k));
        }
        self.applied.push((clone, param, known.clone()));
        self.made.push((func, param, known, clone));
        pending.push(clone);
        Some(clone)
    }
}

/// The symbol of `original`'s clone for param `param` pointing to `known`: named by what it
/// specializes (a hash of the known fields, with functions, externs and named statics by
/// symbol and aggregates by name), not by how many clones the program made before it. An edit
/// that adds a clone elsewhere then renames none, and the units that call them keep their code
/// (#2943). A name some function has already (a hash collision) gets a number after it.
fn clone_symbol(program: &Program, original: &str, param: usize, known: &Known) -> String {
    let mut text = String::new();
    describe_known(program, known, &mut text);
    let hash = (text.bytes()).fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let base = format!("{original}$spec{param}_{hash:016x}");
    let taken = |s: &str| program.funcs.iter().any(|f| f.symbol == s);
    if !taken(&base) {
        return base;
    }
    (1..)
        .map(|n| format!("{base}_{n}"))
        .find(|s| !taken(s))
        .unwrap_or(base)
}

/// `known` as text for [`clone_symbol`], with no index of `program`'s in it.
fn describe_known(program: &Program, known: &Known, out: &mut String) {
    use std::fmt::Write;
    let agg = program.aggs.get(known.agg.0 as usize);
    let _ = write!(out, "{}{{", agg.map_or("?", |a| a.name.as_str()));
    for (field, value, ty) in &known.fields {
        let _ = write!(out, "{field}:{ty:?}=");
        describe_const(program, value, out);
        out.push(';');
    }
    for (field, nested) in &known.nested {
        let _ = write!(out, "{field}:");
        describe_known(program, nested, out);
    }
    out.push('}');
}

/// A constant for [`describe_known`]: by symbol where it names a function, extern or static.
fn describe_const(program: &Program, value: &Const, out: &mut String) {
    use std::fmt::Write;
    let _ = match value {
        Const::Func(f) => match program.funcs.get(f.0 as usize) {
            Some(f) => write!(out, "fn {}", f.symbol),
            None => write!(out, "fn ?"),
        },
        Const::Extern(e) => match program.externs.get(e.0 as usize) {
            Some(e) => write!(out, "extern {}", e.symbol),
            None => write!(out, "extern ?"),
        },
        Const::Static(s) => match program.statics.get(s.0 as usize) {
            Some(StaticData {
                symbol: Some(name), ..
            }) => write!(out, "static {name}"),
            Some(data) => write!(out, "data {:?} {}", data.bytes, data.align),
            None => write!(out, "static ?"),
        },
        other => write!(out, "{other:?}"),
    };
}

/// A direct call's callee and its arguments that pass a known-code pointer to a read-only
/// param: (param, fields), in argument order.
fn specializable(
    term: &Terminator,
    ro: &ReadOnly,
    facts: &Facts,
) -> Option<(FuncId, Vec<(usize, Known)>)> {
    let Terminator::Call {
        callee: Callee::Func(id),
        args,
        ..
    } = term
    else {
        return None;
    };
    let candidates = args
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let Operand::Copy(place) = a else {
                return None;
            };
            let known = facts
                .pointers
                .get(&place.local)
                .filter(|_| is_bare(a, place.local))?;
            (known.has_code() && ro.get(id.0 as usize, i)).then(|| (i, known.clone()))
        })
        .collect();
    Some((*id, candidates))
}
