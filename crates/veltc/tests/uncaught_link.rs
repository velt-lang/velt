//! What a `throw` that can go uncaught links (#4664). Its report's header names the error's class
//! in Node's forms (std/lang/hooks/error.velt `uncaughtHeader`); looking at the class name with
//! `endsWith` and `includes` linked std's whole string search (two-way search, the byte and
//! code-unit scans, the code-unit positions) into every such program, a dead `throw` alone adding
//! +48% to a small program's build. The header compares bytes now; this test keeps the search
//! out of a program that searches no string itself.

mod no_window;
mod test_dir;

/// The names of the functions in the release VIR of `src`, compiled as `main.velt`.
fn functions(src: &str) -> Vec<String> {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // `fn#12 internal <name>(…) -> … {`
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("fn#"))
        .filter_map(|l| l.split_whitespace().nth(2))
        .map(|n| n.split('(').next().unwrap_or(n).to_string())
        .collect()
}

/// The modules of std's string search, as they appear in mangled names.
const SEARCH: [&str; 6] = [
    "P6stringP6search",
    "P6stringP8two__way",
    "P6stringP10byte__scan",
    "P6stringP12needle__scan",
    "P6stringP12half__needle",
    "P6stringP9positions",
];

fn searching(fns: &[String]) -> Vec<&String> {
    fns.iter()
        .filter(|f| SEARCH.iter().any(|m| f.contains(m)))
        .collect()
}

#[test]
fn an_uncaught_throw_links_no_string_search() {
    // The throw is on a path that never runs; what decides it is opaque to the compiler.
    let src = "function main(): void {\n  const n = process.argv.length;\n  if (n > 5) {\n    throw new TypeError(\"x\");\n  }\n  console.log(\"hello\");\n}\n";
    let fns = functions(src);
    assert!(
        fns.iter().any(|f| f.contains("uncaughtWrite")),
        "the program has no uncaught report: {fns:?}"
    );
    let found = searching(&fns);
    assert!(
        found.is_empty(),
        "an uncaught throw links std's string search: {found:?}"
    );
}

#[test]
fn a_subclass_with_its_own_name_links_no_string_search() {
    // The header's other forms (`E [TypeError]: m`, `MyTypeError: m`) need the class name.
    let src = "class E extends TypeError {}\nclass MyTypeError extends TypeError {}\nfunction main(): void {\n  const n = process.argv.length;\n  if (n > 5) {\n    throw new E(\"x\");\n  }\n  if (n > 6) {\n    throw new MyTypeError(\"y\");\n  }\n  console.log(\"hello\");\n}\n";
    let found = searching(&functions(src)).len();
    assert_eq!(
        found, 0,
        "an uncaught throw of a subclass links std's string search"
    );
}
