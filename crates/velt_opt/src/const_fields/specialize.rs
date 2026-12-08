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
//! so later rounds reuse them instead of cloning clones. A clone is named after what it is: its
//! function's symbol and a hash of the param and the known fields, written by name (a function
//! by its symbol, an aggregate by its name and size), so the same specialization has the same
//! symbol in every program and in whatever order the run comes to it.

use velt_vir::vir::{Callee, Const, FuncId, Linkage, Local, Operand, Program, Terminator};

use super::fields::{rewrite, Facts, Known};
use super::readonly::{is_bare, ReadOnly};
use crate::inline::cost;

/// Callees bigger than this are not cloned (keeps code growth bounded).
const MAX_CLONE_COST: u64 = 6_000;
/// Clones of one function at most.
const MAX_CLONES_PER_FUNCTION: usize = 8;
/// Clones made per optimization run at most: a bound on code growth. A run that reaches it made
/// its clones in the order it met the calls, which depends on the whole program
/// ([`Specializations::capped`]).
const MAX_CLONES: usize = 256;

/// Clones made so far in this optimization run.
#[derive(Default)]
pub(crate) struct Specializations {
    /// (original, param, fields) → clone.
    made: Vec<(FuncId, usize, Known, FuncId)>,
    /// Clone → the (param, fields) substitutions it already has.
    applied: Vec<(FuncId, usize, Known)>,
    /// The run reached [`MAX_CLONES`] (and made fewer clones than the calls asked for).
    capped: bool,
}

impl Specializations {
    /// Whether the run reached [`MAX_CLONES`]: which clones it made then depends on the order
    /// it met the calls in, so its output is not a function of each function's inputs.
    // Read by the optimized-VIR cache's store step (`cache`), which comes with the splicing.
    #[allow(dead_code)]
    pub(crate) fn capped(&self) -> bool {
        self.capped
    }
}

/// The symbol of `symbol`'s clone for `param` with `known` fields: `symbol$spec_<hash>`, a hash
/// of the param and the fields by name. Two specializations with the same hash (in practice
/// never) get `_<n>` after it so that symbols stay unique.
fn clone_symbol(program: &Program, symbol: &str, param: usize, known: &Known) -> String {
    let mut text = format!("{param}:");
    describe(program, known, &mut text);
    let hash = velt_vir::fingerprint::fingerprint(&text) as u64;
    let base = format!("{symbol}$spec_{hash:016x}");
    let taken = |s: &str| program.funcs.iter().any(|f| f.symbol == s);
    if !taken(&base) {
        return base;
    }
    (1..)
        .map(|n| format!("{base}_{n}"))
        .find(|s| !taken(s))
        .unwrap_or(base)
}

/// `known` as text that names everything by what it is.
fn describe(program: &Program, known: &Known, out: &mut String) {
    use std::fmt::Write as _;
    let agg = program.aggs.get(known.agg.0 as usize);
    let _ = write!(
        out,
        "{{{}/{}",
        agg.map_or("?", |a| a.name.as_str()),
        agg.map_or(0, |a| a.size)
    );
    for (field, value, ty) in &known.fields {
        let _ = write!(out, " {field}=");
        match value {
            Const::Int(v) => {
                let _ = write!(out, "i{v}");
            }
            Const::Float(v) => {
                let _ = write!(out, "f{}", v.to_bits());
            }
            Const::Bool(v) => {
                let _ = write!(out, "b{v}");
            }
            Const::Unit => out.push('u'),
            Const::Static(s) => {
                let data = program.statics.get(s.0 as usize);
                let _ = write!(out, "s{:?}", data.map(|d| (&d.bytes, &d.symbol)));
            }
            Const::Func(f) => {
                let name = program
                    .funcs
                    .get(f.0 as usize)
                    .map_or("?", |f| f.symbol.as_str());
                let _ = write!(out, "f{name}");
            }
            Const::Extern(e) => {
                let name = (program.externs.get(e.0 as usize)).map_or("?", |e| e.symbol.as_str());
                let _ = write!(out, "e{name}");
            }
        }
        match ty {
            velt_vir::vir::Ty::Agg(a) => {
                let name = program
                    .aggs
                    .get(a.0 as usize)
                    .map_or("?", |a| a.name.as_str());
                let _ = write!(out, ":agg {name}");
            }
            scalar => {
                let _ = write!(out, ":{scalar:?}");
            }
        }
    }
    for (field, nested) in &known.nested {
        let _ = write!(out, " {field}->");
        describe(program, nested, out);
    }
    out.push('}');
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
        let of_func = self.made.iter().filter(|(f, ..)| *f == func).count();
        if of_func >= MAX_CLONES_PER_FUNCTION || cost(original) > MAX_CLONE_COST {
            return None;
        }
        if self.made.len() >= MAX_CLONES {
            self.capped = true;
            return None;
        }
        let mut body = original.clone();
        body.symbol = clone_symbol(program, &original.symbol, param, &known);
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
