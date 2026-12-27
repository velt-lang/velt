//! What a source generator's host reaches outside itself, through std's prebuilt objects too.

use std::collections::{BTreeSet, HashMap};

use velt_vir::vir::{FuncId, Linkage, Program};

use super::*;

/// What a source generator host reaches outside itself (docs/internals/design/source-generators.md
/// §5): `-` or the reasons. The host's own plumbing (`velt/generate`, which reads the requests
/// from standard input) is left out: what counts is what the generators it registers reach.
///
/// What std's prebuilt objects define is declared in `program` (`std_cache::prebuilt`): `known` says
/// what an entry of theirs reaches, as the object's world did ([`object_reaches`]).
pub(crate) fn generator_reaches(program: &Program, known: &HashMap<String, Vec<String>>) -> String {
    let index: HashMap<&str, usize> = (program.funcs.iter().enumerate())
        .filter(|(_, f)| !f.blocks.is_empty())
        .map(|(i, f)| (f.symbol.as_str(), i))
        .collect();
    let skip = |id: FuncId| not_a_generators(&program.funcs[id.0 as usize].symbol);
    let mut from: Vec<FuncId> = (program.funcs.iter().enumerate())
        .filter(|(_, f)| f.linkage == Linkage::Export)
        .map(|(i, _)| FuncId(i as u32))
        .collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut outside: BTreeSet<String> = BTreeSet::new();
    // By symbol: an entry of an object may call the program's own functions, and other objects'.
    while !from.is_empty() {
        let mut next: Vec<String> = reached(program, &from, &skip);
        from.clear();
        while let Some(symbol) = next.pop() {
            if !seen.insert(symbol.clone()) || not_a_generators(&symbol) {
                continue;
            }
            match (known.get(&symbol), index.get(symbol.as_str())) {
                (Some(more), _) => next.extend(more.iter().cloned()),
                (None, Some(&at)) => from.push(FuncId(at as u32)),
                (None, None) => {
                    outside.insert(symbol);
                }
            }
        }
    }
    let outside: Vec<&str> = outside.iter().map(String::as_str).collect();
    reasons_of(&outside)
}

/// The symbols `from` reach that `program` doesn't define: externs, and functions of other objects.
fn reached(program: &Program, from: &[FuncId], skip: &dyn Fn(FuncId) -> bool) -> Vec<String> {
    let (externs, declared) = velt_opt::reached_from(program, from, skip);
    let externs = externs.into_iter().map(|e| program.ext(e).symbol.clone());
    let declared = (declared.into_iter()).map(|f| program.funcs[f.0 as usize].symbol.clone());
    externs.chain(declared).collect()
}

/// What each function that `program`, the world of one of std's prebuilt objects, exports reaches
/// outside the object: a line `<symbol>\t<symbol> <symbol>…` for each, for a generator's host that calls
/// it ([`generator_reaches`]). Asked before the optimizer inlines what is known by its name. `names`:
/// the functions' own symbols, before the entries took theirs.
pub(crate) fn object_reaches(program: &Program, names: &[String]) -> Vec<String> {
    let skip = |id: FuncId| (names.get(id.0 as usize)).is_some_and(|n| not_a_generators(n));
    (program.funcs.iter().enumerate())
        .filter(|(_, f)| f.linkage == Linkage::Export && !f.blocks.is_empty())
        .map(|(i, f)| {
            let mut out = reached(program, &[FuncId(i as u32)], &skip);
            // What is known to be pure needs no word.
            out.retain(|s| reason(s).is_some() && !not_a_generators(s));
            out.sort();
            out.dedup();
            format!("{}\t{}", f.symbol, out.join(" "))
        })
        .collect()
}

/// Is the function `symbol` the host's own plumbing, or one of std's that what a generator computes
/// doesn't depend on?
fn not_a_generators(symbol: &str) -> bool {
    // `std/generate::…` and `std/generate/<file>::…`; and the C functions the executor in Velt
    // exports (`std_sched_…`: its waker tables and worker threads), live in every program that
    // loads it, which a generator's request never reaches.
    symbol.starts_with("_V3stdP8generateN")
        || symbol.starts_with("_V3stdP8generateP")
        || symbol.starts_with("std_sched_")
        || is_cpu_start(symbol)
        || is_output_writer(symbol)
        || is_lock_wait(symbol)
        || is_map_secret(symbol)
        || is_heap_check(symbol)
}
