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

/// `PROGRAM` with one thing changed: what, how many functions are compiled for it at most, and how.
const EDITS: [(&str, usize, &str, &str); 7] = [
    (
        "a line more above everything",
        0,
        "class Row {",
        "// rows\nclass Row {",
    ),
    ("another constant", 1, "s = -s", "s = 5 - s"),
    (
        "another constant passed",
        2,
        "sum(rows, 0)",
        "sum(rows, 700)",
    ),
    ("another text", 2, "no row ", "no such row "),
    (
        "a variable's name",
        1,
        "let s = from;\n  for (const r of rows) s += r.n;\n  if (from > 100) s = -s;\n  return s;",
        "let t = from;\n  for (const r of rows) t += r.n;\n  if (from > 100) t = -t;\n  return t;",
    ),
    ("a field's type", 20, "public n: number", "public n: i32"),
    ("a function less", 5, "names(rows)", "rows.length"),
];

/// Builds `program` in `dir` to an object: its bytes, and how many of its functions came from the
/// build cache, and of how many.
fn build(dir: &Path, program: &str, kept: &str) -> (Vec<u8>, usize, usize) {
    build_with(dir, program, kept, &dir.join("cache"), &[])
}

/// [`build`] with the build cache `cache` and the options `more`.
fn build_with(
    dir: &Path,
    program: &str,
    kept: &str,
    cache: &Path,
    more: &[&str],
) -> (Vec<u8>, usize, usize) {
    std::fs::write(dir.join("main.velt"), program).unwrap();
    // What Cranelift made of the same IR is a cache of its own: without it, a function that comes
    // from the cache was found by its lowered code.
    for version in std::fs::read_dir(cache).into_iter().flatten().flatten() {
        let _ = std::fs::remove_dir_all(version.path().join("cl"));
    }
    let object = dir.join(format!("{kept}.o"));
    let _ = std::fs::remove_file(&object);
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--timings", "--emit", "obj", "main.velt", "-o"])
        .arg(&object)
        .args(more)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", cache)
        .env("VELT_KEPT_FUNCTIONS", kept)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    let line = said.lines().find(|l| l.contains("from the build cache"));
    let line = line.unwrap_or_else(|| panic!("{said}"));
    let mut words = line.split('(').next_back().unwrap_or("").split(' ');
    let found = words.next().and_then(|n| n.parse().ok());
    let _of = words.next();
    let of = words.next().and_then(|n| n.parse().ok());
    let (Some(found), Some(of)) = (found, of) else {
        panic!("{line}")
    };
    (std::fs::read(&object).unwrap(), found, of)
}

#[test]
fn an_object_with_kept_functions_is_the_one_compiled_whole() {
    let dir = test_dir::TestDir::new();
    let (first, found, _) = build(dir.path(), PROGRAM, "on");
    // Functions of one program that are the same IR are compiled once in any case.
    assert!(found < 100, "{found} from an empty cache");
    let (whole, found, _) = build(dir.path(), PROGRAM, "off");
    assert!(found < 100, "{found}, asked to compile everything");
    assert!(first == whole);
    for (what, most, from, to) in EDITS {
        let program = PROGRAM.replace(from, to);
        assert_ne!(program, PROGRAM, "{what}");
        let (kept, found, of) = build(dir.path(), &program, "on");
        let (whole, ..) = build(dir.path(), &program, "off");
        // All but the ones whose code is another, wherever the edit moved the others.
        let compiled = of - found;
        assert!(compiled <= most, "{what}: {compiled} functions compiled");
        assert!(kept == whole, "{what}: another object");
    }
}

/// A package that lies elsewhere for another project is taken with the lines and the file it has
/// there.
#[test]
fn a_package_s_functions_are_taken_wherever_it_lies() {
    let tmp = test_dir::TestDir::new();
    let cache = tmp.path().join("cache");
    let program = "import { largest } from \"lib\";\nfunction main() {\n  \
                   console.log(largest([1, 5, process.argv.length]));\n}\n";
    let project = |name: &str, kept: &str, more: &[&str]| {
        let (app, lib) = (tmp.path().join(name).join("app"), tmp.path().join(name));
        let lib = lib.join(format!("{name}-lib"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(lib.join("src")).unwrap();
        let package = |dir: &Path, name: &str, more: &str| {
            let text = format!(
                "import type {{ Package }} from \"velt/package\";\n\
                 export const pkg: Package = {{ name: {name:?}, version: \"0.1.0\"{more} }};\n"
            );
            std::fs::write(dir.join("package.velt"), text).unwrap();
        };
        package(&lib, "lib", "");
        let path = format!(", dependencies: {{ lib: {{ path: \"../{name}-lib\" }} }}");
        package(&app, "app", &path);
        std::fs::write(
            lib.join("src/lib.velt"),
            "export function largest(of: number[]): number {\n  let max = of[0]!;\n  \
             for (const n of of) {\n    if (n > max) max = n;\n  }\n  return max;\n}\n",
        )
        .unwrap();
        build_with(&app, program, kept, &cache, more)
    };
    // Its lines and panics, and with `-g` its variables too.
    for more in [&[][..], &["-g"]] {
        project("here", "on", more);
        let (kept, found, of) = project("there", "on", more);
        assert_eq!(found, of, "a function was compiled again: {more:?}");
        let (whole, ..) = project("there", "off", more);
        assert!(kept == whole, "another object: {more:?}");
        let text = String::from_utf8_lossy(&kept);
        assert!(text.contains("there-lib") && !text.contains("/here-lib"));
    }
}
