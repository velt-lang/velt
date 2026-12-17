//! No runtime of Rust code is left (#2196 M5), and its names went with it: no contract in
//! docs/internals/contracts names `velt_rt` (the deleted crates or their functions), so the
//! contracts describe what lowering calls now, std's hooks and the backends' own operations.

use std::path::Path;

/// The lines of `text` that name the deleted runtime, as `<file>:<line>: <text>`.
fn runtime_names(file: &str, text: &str) -> Vec<String> {
    (text.lines().enumerate())
        .filter(|(_, l)| l.contains("velt_rt"))
        .map(|(i, l)| format!("{file}:{}: {}", i + 1, l.trim()))
        .collect()
}

#[test]
fn a_line_that_names_the_runtime_is_found() {
    let text = "| `schedShare` | `()` | std's hook |\nas `velt_rt_fut_share` was\n";
    assert_eq!(
        runtime_names("x.md", text),
        ["x.md:2: as `velt_rt_fut_share` was"]
    );
    assert!(runtime_names("x.md", "the runtime's hooks\n").is_empty());
}

#[test]
fn the_contracts_name_no_runtime_function() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/internals/contracts");
    let mut found = vec![];
    let mut read = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "md") {
            let text = std::fs::read_to_string(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            found.extend(runtime_names(&name, &text));
            read += 1;
        }
    }
    // That the contracts were read at all: rt_abi.md, rt_abi_async.md and their neighbours.
    assert!(read >= 5, "only {read} contracts in {}", dir.display());
    assert!(
        found.is_empty(),
        "contracts naming the deleted runtime (say which hook or operation serves it, or delete \
         the line):\n{}",
        found.join("\n")
    );
}
