//! A debug build takes the functions earlier builds compiled, found by their lowered code
//! (`driver/one_go/before.rs`): whatever was edited since, its object is the one of a build that
//! compiles every function.

mod no_window;
mod test_dir;

use std::path::Path;

const PROGRAM: &str = r#"class Row {
  constructor(public name: string, public n: number) {}
}
function sum(rows: Row[], from: number): number {
  let s = from;
  for (const r of rows) s += r.n;
  if (from > 100) s = -s;
  return s;
}
function names(rows: Row[]): string {
  return rows.map((r) => r.name).join(",");
}
function check(rows: Row[], at: number): Row {
  if (at >= rows.length) throw new RangeError("no row " + at);
  return rows[at]!;
}
function main() {
  const rows = [new Row("a", 1), new Row("b", 2)];
  console.log(sum(rows, 0), names(rows));
  try {
    check(rows, 7);
  } catch (e) {
    console.log(String(e));
  }
}
"#;

/// `PROGRAM` with one thing changed, and what.
const EDITS: [(&str, &str, &str); 7] = [
    (
        "a line more above everything",
        "class Row {",
        "// rows\nclass Row {",
    ),
    ("another constant", "s = -s", "s = 5 - s"),
    ("another constant passed", "sum(rows, 0)", "sum(rows, 700)"),
    ("another text", "no row ", "no such row "),
    (
        "a variable's name",
        "let s = from;\n  for (const r of rows) s += r.n;\n  if (from > 100) s = -s;\n  return s;",
        "let t = from;\n  for (const r of rows) t += r.n;\n  if (from > 100) t = -t;\n  return t;",
    ),
    ("a field's type", "public n: number", "public n: i32"),
    ("a function less", "names(rows)", "rows.length"),
];

/// Builds `program` in `dir` to an object: its bytes, and how many of its functions came from the
/// build cache.
fn build(dir: &Path, program: &str, kept: &str) -> (Vec<u8>, usize) {
    std::fs::write(dir.join("main.velt"), program).unwrap();
    // What Cranelift made of the same IR is a cache of its own: without it, a function that comes
    // from the cache was found by its lowered code.
    let cache = dir.join("cache");
    for version in std::fs::read_dir(&cache).into_iter().flatten().flatten() {
        let _ = std::fs::remove_dir_all(version.path().join("cl"));
    }
    let object = dir.join(format!("{kept}.o"));
    let _ = std::fs::remove_file(&object);
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--timings", "--emit", "obj", "main.velt", "-o"])
        .arg(&object)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", &cache)
        .env("VELT_KEPT_FUNCTIONS", kept)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    let line = said.lines().find(|l| l.contains("from the build cache"));
    let line = line.unwrap_or_else(|| panic!("{said}"));
    let found = line
        .split('(')
        .next_back()
        .and_then(|l| l.split(' ').next());
    let found = found.and_then(|n| n.parse().ok());
    (
        std::fs::read(&object).unwrap(),
        found.unwrap_or_else(|| panic!("{line}")),
    )
}

#[test]
fn an_object_with_kept_functions_is_the_one_compiled_whole() {
    let dir = test_dir::TestDir::new();
    let (first, found) = build(dir.path(), PROGRAM, "on");
    // Functions of one program that are the same IR are compiled once in any case.
    assert!(found < 100, "{found} from an empty cache");
    let (whole, found) = build(dir.path(), PROGRAM, "off");
    assert!(found < 100, "{found}, asked to compile everything");
    assert!(first == whole);
    for (what, from, to) in EDITS {
        let program = PROGRAM.replace(from, to);
        assert_ne!(program, PROGRAM, "{what}");
        let (kept, found) = build(dir.path(), &program, "on");
        let (whole, _) = build(dir.path(), &program, "off");
        assert!(found > 100, "{what}: only {found} functions were taken");
        assert!(kept == whole, "{what}: another object");
    }
}
