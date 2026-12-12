//! The runtime exports the whole documented ABI: every `velt_rt_*` function in the symbol tables
//! of docs/internals/contracts/rt_abi*.md is one velt_rt_wasm exports, by velt_common's
//! tests/runtime_exports.txt (which its `hook_replaces` test keeps equal to the sources). Native
//! programs have no runtime since #2196 M5: std's hooks and velt_support's archive serve them.

use std::collections::BTreeSet;

/// velt_rt_wasm's exports: the lines `velt_rt_wasm <symbol>`.
fn exports() -> BTreeSet<&'static str> {
    include_str!("../../velt_common/tests/runtime_exports.txt")
        .lines()
        .filter_map(|l| l.strip_prefix("velt_rt_wasm "))
        .collect()
}

/// `velt_rt_*` identifiers in a contract document's tables (lines starting with `|`).
fn documented(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let table: String = text
        .lines()
        .filter(|l| l.trim_start().starts_with('|'))
        .collect::<Vec<_>>()
        .join("\n");
    let mut rest = table.as_str();
    while let Some(i) = rest.find("velt_rt_") {
        let name: String = rest[i..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        rest = &rest[i + name.len()..];
        out.insert(name);
    }
    out
}

/// The symbols whose table row says velt_rt no longer defines them: the first cell of a row
/// marked "WebAssembly only" (velt_rt_wasm keeps its own, #2196), or of a row whose description
/// starts "No runtime" (std defines it on every target, #3905).
fn not_velt_rts(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| l.trim_start().starts_with('|'))
        .filter_map(|l| {
            let cells: Vec<&str> = l.trim_start().trim_start_matches('|').split('|').collect();
            let std_only = cells
                .get(2)
                .is_some_and(|d| d.trim().starts_with("No runtime"));
            (l.contains("WebAssembly only") || std_only).then(|| cells[0])
        })
        .flat_map(documented_cell)
        .collect()
}

#[test]
fn rows_no_runtime_defines_are_not_velt_rts() {
    let doc = "| `velt_rt_a` | `()` | No runtime defines it: std's hook. |\n\
               | `velt_rt_b` | `()` | WebAssembly only (velt_rt_wasm). |\n\
               | `velt_rt_c` | `()` | Takes `velt_rt_a`; No runtime is involved. |\n";
    let names: Vec<String> = not_velt_rts(doc).into_iter().collect();
    assert_eq!(names, ["velt_rt_a", "velt_rt_b"]);
}

/// `velt_rt_*` identifiers in one cell.
fn documented_cell(cell: &str) -> BTreeSet<String> {
    documented(&format!("|{cell}"))
}

#[test]
fn the_runtime_exports_the_documented_abi() {
    let docs = [
        include_str!("../../../docs/internals/contracts/rt_abi.md"),
        include_str!("../../../docs/internals/contracts/rt_abi_async.md"),
    ];
    let exports = exports();
    let not_ours: BTreeSet<String> = docs.iter().flat_map(|d| not_velt_rts(d)).collect();
    let documented: BTreeSet<String> = docs
        .iter()
        .flat_map(|d| documented(d))
        .filter(|n| n != "velt_rt_wasm" && !not_ours.contains(n))
        .collect();
    // That the tables were read at all, not how big the native ABI is: it shrinks as std takes
    // it over (#2196).
    assert!(documented.len() >= 3, "found only {documented:?}");
    // A few rows of both tables: a parse that drops rows misses one (when std takes one over,
    // name another).
    for known in ["velt_rt_alloc", "velt_rt_realloc", "velt_rt_free"] {
        assert!(
            documented.contains(known),
            "{known} not read from the tables"
        );
    }
    let missing: Vec<&String> = documented
        .iter()
        .filter(|n| !exports.contains(n.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "documented but not exported: {missing:?}"
    );
}
