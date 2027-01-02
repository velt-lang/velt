//! std's code that runs rarely, or whose work is writing to a terminal: in a release program for
//! WebAssembly nothing small is copied into its loops (`Budget::enter`). There it was most of what
//! such code weighs: a program that prints an object and starts a task is 2.7% smaller without, and
//! no row of it slower. Elsewhere it has the allowance of any function of std's.

/// Modules of std/lang/hooks by how their names begin: what prints a value, and what the executor
/// does about tasks and promises that fail or are never settled.
const RARE: &[&str] = &[
    "inspect",
    "sched_end",
    "sched_fire",
    "sched_join_dead",
    "sched_node_catch",
    "sched_node_lost",
    "sched_node_report",
    "sched_task_lost",
    "sched_workers",
];

/// Glue that prints a value of a type (velt_vir `lower/glue/format.rs`), by its symbols.
const GLUE: &[&str] = &["_Gformat_", "_Gobjformat_", "_Gdynformat_"];

/// Is the function with this symbol such code?
pub(super) fn is(symbol: &str) -> bool {
    match symbol.strip_prefix("_V3stdP4langP5hooksP") {
        Some(rest) => {
            // The module's name after its length, `_` written twice.
            let name = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            RARE.iter().any(|m| begins(name, m))
        }
        None => GLUE.iter().any(|g| symbol.starts_with(g)),
    }
}

/// Does the mangled `name` begin with `module`?
fn begins(name: &str, module: &str) -> bool {
    let mut rest = name;
    module.split('_').enumerate().all(|(i, word)| {
        let at = if i == 0 {
            Some(rest)
        } else {
            rest.strip_prefix("__")
        };
        let found = at.and_then(|r| r.strip_prefix(word));
        rest = found.unwrap_or(rest);
        found.is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::{is, RARE};

    #[test]
    fn a_symbol_tells_its_module() {
        for yes in [
            "_V3stdP4langP5hooksP22inspect__layout__parseN5entry",
            "_V3stdP4langP5hooksP7inspectN15inspectElements_T30Option",
            "_V3stdP4langP5hooksP18sched__node__reportN6report_LA",
            "_Gdynformat_12string_5b_5d",
        ] {
            assert!(is(yes), "{yes}");
        }
        for no in [
            "_V3stdP4langP5hooksP10sched__runN5drain_LA",
            "_V3stdP4langP5hooksP11sched__nodeN3run",
            "_V4main",
            "_V7inspectN3run",
            "_Gdrop_6string",
        ] {
            assert!(!is(no), "{no}");
        }
    }

    /// A module renamed would leave the list without a word.
    #[test]
    fn every_name_is_a_module() {
        let hooks = concat!(env!("CARGO_MANIFEST_DIR"), "/../../std/lang/hooks");
        for m in RARE {
            let file = format!("{hooks}/{m}.velt");
            assert!(std::path::Path::new(&file).exists(), "{file}");
        }
    }
}
