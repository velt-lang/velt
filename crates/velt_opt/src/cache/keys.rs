//! The key of each group of the lowered program (design on #2943): a group is a strongly
//! connected component of the graph of references between functions (direct calls, addresses
//! taken in code, functions reached through the statics code refers to), and its key covers what
//! the release pipeline reads to optimize it:
//!
//! - each member's code, by `velt_vir::fingerprint`'s link text (callees and externs by symbol,
//!   aggregates by structure, statics by contents), its parameter attributes and the flags the
//!   pipeline reads (linkage, `@inline`, `@cold`, call-site hints);
//! - each member's parameter facts from its callers (`numrep::params`, the join of the constants
//!   every call passes) and its call-site count and address-taken flag (the inliner's
//!   single-call-site rule);
//! - for every function a member refers to outside the group: that group's key, its call-site
//!   count and its address-taken flag. A callee's change reaches every caller that might have read
//!   its body or a summary of it.
//!
//! A group with a function of the root module has no key: the root module shares one inlining
//! budget whose state depends on the whole program, and it is the code an edit changes anyway.
//! Nor has a group whose functions describe variables for debuggers (`codec`), and every group
//! that refers to a group without a key.

use std::fmt::Write as _;

use velt_vir::fingerprint::{fingerprint, Canon, Fingerprint, Mode};
use velt_vir::vir::{Const, FuncId, Operand, Program, StaticId};

use crate::callgraph::{address_refs, direct_calls, CallGraph};
use crate::numrep::params::ParamFacts;
use crate::visit::{stmt_operands, term_operands};

/// Per function of `program`: its group's key, or `None` when its group has none.
pub(crate) fn keys(program: &Program, params: &ParamFacts) -> Vec<Option<Fingerprint>> {
    let n = program.funcs.len();
    let graph = CallGraph::of(program);
    let refs: Vec<Vec<usize>> = (0..n).map(|f| references(program, f)).collect();
    let canon = Canon::new(program, Mode::Link);
    let mut key: Vec<Option<Fingerprint>> = vec![None; n];
    let mut group_of = vec![usize::MAX; n];
    // Callees before callers.
    for (g, members) in crate::scc::sccs(&refs).into_iter().enumerate() {
        for &m in &members {
            group_of[m] = g;
        }
        let k = group_key(
            program, &canon, &graph, params, &refs, &members, &group_of, &key,
        );
        for &m in &members {
            key[m] = k;
        }
    }
    key
}

/// The functions `f` refers to: its direct callees, the functions whose address its code takes,
/// and the functions in the relocations of the statics it refers to, through statics' own
/// relocations.
fn references(program: &Program, f: usize) -> Vec<usize> {
    let func = &program.funcs[f];
    let n = program.funcs.len();
    let mut out: Vec<usize> = (direct_calls(func).chain(address_refs(func)))
        .map(|id| id.0 as usize)
        .collect();
    let mut statics: Vec<usize> = Vec::new();
    let mut operand = |o: &Operand| {
        if let Operand::Const(Const::Static(StaticId(s)), _) = o {
            statics.push(*s as usize);
        }
    };
    for b in &func.blocks {
        for st in &b.stmts {
            stmt_operands(st, &mut operand);
        }
        term_operands(&b.term, &mut operand);
    }
    let mut seen = vec![false; program.statics.len()];
    while let Some(s) = statics.pop() {
        let Some(data) = program.statics.get(s) else {
            continue;
        };
        if std::mem::replace(&mut seen[s], true) {
            continue;
        }
        for (_, c) in &data.relocs {
            match c {
                Const::Func(FuncId(g)) => out.push(*g as usize),
                Const::Static(StaticId(t)) => statics.push(*t as usize),
                Const::Int(_)
                | Const::Float(_)
                | Const::Bool(_)
                | Const::Unit
                | Const::Extern(_) => {}
            }
        }
    }
    out.retain(|&g| g < n);
    out.sort_unstable();
    out.dedup();
    out
}

/// The key of the group `members` (module docs), given the keys of the groups before it.
#[allow(clippy::too_many_arguments)]
fn group_key(
    program: &Program,
    canon: &Canon,
    graph: &CallGraph,
    params: &ParamFacts,
    refs: &[Vec<usize>],
    members: &[usize],
    group_of: &[usize],
    key: &[Option<Fingerprint>],
) -> Option<Fingerprint> {
    let mut sorted: Vec<usize> = members.to_vec();
    sorted.sort_by(|&a, &b| program.funcs[a].symbol.cmp(&program.funcs[b].symbol));
    let mut text = format!("group v{}\n", super::version());
    for &m in &sorted {
        let f = &program.funcs[m];
        if velt_vir::mangle::is_root_module(&f.symbol) || f.locals.iter().any(|l| l.debug.is_some())
        {
            return None;
        }
        let _ = writeln!(
            text,
            "{}\nlinkage={:?} inline={:?} cold={} rare={} stops_unwind={} attrs={:?}",
            canon.text(f),
            f.linkage,
            f.inline,
            f.cold,
            f.rare,
            f.stops_unwind,
            f.param_attrs
        );
        let hints: Vec<&str> = (f.inline_calls.iter())
            .filter_map(|c| program.funcs.get(c.0 as usize).map(|c| c.symbol.as_str()))
            .collect();
        let _ = writeln!(
            text,
            "hints={hints:?} params={:?} sites={} taken={}",
            params.get(&f.symbol),
            graph.call_sites[m],
            graph.address_taken[m]
        );
    }
    let mut outside: Vec<usize> = (sorted.iter())
        .flat_map(|&m| refs[m].iter().copied())
        .filter(|&r| group_of[r] != group_of[members[0]])
        .collect();
    outside.sort_by(|&a, &b| program.funcs[a].symbol.cmp(&program.funcs[b].symbol));
    outside.dedup();
    for r in outside {
        let k = key[r]?;
        let _ = writeln!(
            text,
            "ref {} {k:032x} sites={} taken={}",
            program.funcs[r].symbol, graph.call_sites[r], graph.address_taken[r]
        );
    }
    Some(fingerprint(&text))
}

/// `VELT_OPT_KEYS_DUMP=<file>`: every function's symbol and its group's key (or `-`), one per
/// line, appended to the file: two builds' dumps show which groups an edit changed.
pub(crate) fn dump(program: &Program, params: &ParamFacts) {
    let Some(path) = std::env::var_os("VELT_OPT_KEYS_DUMP") else {
        return;
    };
    let keys = keys(program, params);
    let mut out = String::new();
    for (f, k) in program.funcs.iter().zip(&keys) {
        match k {
            Some(k) => {
                let _ = writeln!(out, "{}\t{k:032x}", f.symbol);
            }
            None => {
                let _ = writeln!(out, "{}\t-", f.symbol);
            }
        }
    }
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(out.as_bytes());
    }
}
