//! No runtime of Rust code is left (#2196 M5): every `velt_rt_*` function in the symbol tables of
//! docs/internals/contracts/rt_abi*.md is in a row that says no runtime defines it (std's hooks
//! or the backends serve it), so the contracts promise no symbol a program could link to.

use std::collections::BTreeSet;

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
        // The deleted crate's name, in a row's history ("velt_rt_wasm's with its executor"), is
        // no symbol.
        if name != "velt_rt_" && name != "velt_rt_wasm" {
            out.insert(name);
        }
    }
    out
}

/// The symbols of the rows whose third cell starts "No runtime": the first cell's names.
fn no_runtime_rows(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| l.trim_start().starts_with('|'))
        .filter_map(|l| {
            let cells: Vec<&str> = l.trim_start().trim_start_matches('|').split('|').collect();
            let none = cells
                .get(2)
                .is_some_and(|d| d.trim().starts_with("No runtime"));
            none.then(|| documented(&format!("|{}", cells[0])))
        })
        .flatten()
        .collect()
}

#[test]
fn rows_no_runtime_defines_are_read_from_the_first_cell() {
    let doc = "| `velt_rt_a` | `()` | No runtime defines it: std's hook. |\n\
               | `velt_rt_c` | `()` | Takes `velt_rt_a`; No runtime is involved. |\n";
    let names: Vec<String> = no_runtime_rows(doc).into_iter().collect();
    assert_eq!(names, ["velt_rt_a"]);
}

#[test]
fn the_contracts_document_no_runtime_symbol() {
    let docs = [
        include_str!("../../../docs/internals/contracts/rt_abi.md"),
        include_str!("../../../docs/internals/contracts/rt_abi_async.md"),
    ];
    let none: BTreeSet<String> = docs.iter().flat_map(|d| no_runtime_rows(d)).collect();
    // That the tables were read at all: futures' rows, which lowering's calls name and std's
    // hooks define.
    for known in ["velt_rt_fut_share", "velt_rt_fut_id", "velt_rt_fut_peek"] {
        assert!(none.contains(known), "{known} not read from the tables");
    }
    let promised: Vec<String> = docs
        .iter()
        .flat_map(|d| documented(d))
        .filter(|n| !none.contains(n))
        .collect();
    assert!(
        promised.is_empty(),
        "documented as runtime symbols, but no runtime is left: {promised:?} (say \"No runtime \
         defines it\" in the row's third cell, or delete the row)"
    );
}
