//! The key of each group of the lowered program (design on #2943): a group is a strongly
//! connected component of the graph of references between functions (direct calls, addresses
//! taken in code, functions reached through the statics code refers to), and its key covers what
//! the release pipeline reads to optimize it:
//!
//! - each member as the codec writes it (`codec`: every field of the function, callees and
//!   externs by symbol, aggregates by structure, statics by contents, source locations by path),
//!   and whether it is served (`crate::optimize_served`);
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

use velt_vir::fingerprint::{fingerprint, Fingerprint};
use velt_vir::vir::{Const, FuncId, Operand, Program, StaticId};

use crate::callgraph::{address_refs, direct_calls, CallGraph};
use crate::numrep::params::ParamFacts;
use crate::visit::{stmt_operands, term_operands};
use crate::Served;

/// A group of the lowered program: its members (indices) and its key, if it has one.
pub(crate) struct Group {
    pub(crate) members: Vec<usize>,
    pub(crate) key: Option<Fingerprint>,
}

/// Per function of `program`: its group's key, or `None` when its group has none.
pub(crate) fn keys(program: &Program, params: &ParamFacts) -> Vec<Option<Fingerprint>> {
    let mut key = vec![None; program.funcs.len()];
    for g in groups(program, params, Served::default()) {
        for &m in &g.members {
            key[m] = g.key;
        }
    }
    key
}

/// The groups of `program`, callees before callers, with their keys; `served` names the functions
/// whose bodies only the inliner works on (`crate::optimize_served`), which the key covers.
pub(crate) fn groups(program: &Program, params: &ParamFacts, served: Served) -> Vec<Group> {
    let n = program.funcs.len();
    let graph = CallGraph::of(program);
    let refs: Vec<Vec<usize>> = (0..n).map(|f| references(program, f)).collect();
    let names = super::Names::of(program);
    let facts = program_facts(program);
    let mut key: Vec<Option<Fingerprint>> = vec![None; n];
    let mut group_of = vec![usize::MAX; n];
    let mut out = Vec::new();
    // Callees before callers.
    for (g, members) in crate::scc::sccs(&refs).into_iter().enumerate() {
        for &m in &members {
            group_of[m] = g;
        }
        let k = group_key(
            program,
            &Inputs {
                names: &names,
                graph: &graph,
                params,
                served,
                refs: &refs,
                facts: &facts,
            },
            &members,
            &group_of,
            &key,
        );
        for &m in &members {
            key[m] = k;
        }
        out.push(Group { members, key: k });
    }
    out
}

/// What a group's key reads besides its members and the keys before it.
struct Inputs<'a, 'p> {
    names: &'a super::Names<'p>,
    graph: &'a CallGraph,
    params: &'a ParamFacts,
    served: Served<'a>,
    refs: &'a [Vec<usize>],
    facts: &'a str,
}

/// What the pipeline reads of the whole program for every function, as text for every key:
/// whether the program catches (a cleanup pad's `resume` extern, which `promote_memory` keeps
/// promoted memory current for on unwind edges). Whether library functions spend inline
/// allowances of their own, which the program's size sets once the pipeline has started
/// (`inline::Budget::own_allowances`), is added where the entry is looked up (`store`).
fn program_facts(program: &Program) -> String {
    let catches = (program.externs.iter()).any(|e| velt_vir::eh::is_resume(&e.symbol));
    format!("catches={catches}")
}

/// The functions `f` refers to: its direct callees, the functions whose address its code takes,
/// and the functions in the relocations of the statics it refers to, through statics' own
/// relocations.
pub(crate) fn references(program: &Program, f: usize) -> Vec<usize> {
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
fn group_key(
    program: &Program,
    inputs: &Inputs,
    members: &[usize],
    group_of: &[usize],
    key: &[Option<Fingerprint>],
) -> Option<Fingerprint> {
    let Inputs {
        names,
        graph,
        params,
        served,
        refs,
        facts,
    } = inputs;
    let mut sorted: Vec<usize> = members.to_vec();
    sorted.sort_by(|&a, &b| program.funcs[a].symbol.cmp(&program.funcs[b].symbol));
    let mut text = format!("group v{} {facts}\n", super::version());
    for &m in &sorted {
        let f = &program.funcs[m];
        if velt_vir::mangle::is_root_module(&f.symbol) {
            return None;
        }
        // The codec's bytes hold every field of the function (callees and externs by symbol,
        // aggregates by structure, statics by contents, source locations by path), and none
        // for a function describing variables, which has no key.
        let code = super::encode_function(names, f)?;
        let _ = writeln!(
            text,
            "{} {:032x} params={:?} sites={} taken={} served={}",
            f.symbol,
            bytes_fingerprint(&code),
            params.get(&f.symbol),
            graph.call_sites[m],
            graph.address_taken[m],
            !served.optimizes(f)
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

/// [`fingerprint`] of bytes.
pub(crate) fn bytes_fingerprint(bytes: &[u8]) -> Fingerprint {
    use std::hash::{Hash, Hasher};
    let mut a = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut a);
    let mut b = std::collections::hash_map::DefaultHasher::new();
    0x5eed_u32.hash(&mut b);
    bytes.hash(&mut b);
    (u128::from(a.finish()) << 64) | u128::from(b.finish())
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
