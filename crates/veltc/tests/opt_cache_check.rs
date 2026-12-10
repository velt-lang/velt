//! The optimized-VIR cache's checking mode (`VELT_OPT_CACHE_CHECK=1`, velt_opt `cache::store`,
//! #2943): a release build stores each keyed group of functions it optimized in the build cache,
//! and a build after an edit of the entry file finds the library's groups there, each with the
//! very bytes its own optimization produced (a difference would stop the build with an ICE).

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

const BEFORE: &str = r#"
function total(xs: number[]): number {
  let sum = 0;
  for (const x of xs) {
    sum += x;
  }
  return sum;
}

function main() {
  const names = new Map<string, number>();
  names.set("a", 1);
  names.set("b", 2);
  const words = "one two three".split(" ").map((w) => w.toUpperCase());
  console.log(words.join(","), names.get("b"), total([1, 2, 3]));
}
"#;

fn velt(dir: &Path, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_OPT_CACHE_CHECK", "1")
        .env("VELT_OPT_CACHE_REPORT", dir.join("report.txt"))
        .current_dir(dir)
        .output()
        .unwrap()
}

/// The report's `hits=` and `stored=` of the last optimized program.
fn last_report(dir: &Path) -> (usize, usize) {
    let text = std::fs::read_to_string(dir.join("report.txt")).unwrap_or_default();
    let line = text.lines().last().unwrap_or_default().to_string();
    let field = |name: &str| -> usize {
        (line.split_whitespace())
            .find_map(|f| f.strip_prefix(name))
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("no `{name}` in the report `{text}`"))
    };
    (field("hits="), field("stored="))
}

#[test]
fn an_edit_of_the_entry_file_finds_the_library_groups_with_the_same_bytes() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), BEFORE).unwrap();
    let o = velt(dir.path(), &["run", "--release", "main.velt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "ONE,TWO,THREE 2 6\n");
    let (hits, stored) = last_report(dir.path());
    assert!(stored > 0, "hits={hits} stored={stored}");

    // A body edit and a new function in the entry file.
    let after = BEFORE
        .replace("sum += x;", "sum += x * 2;")
        .replace(
            "function main() {",
            "function twice(n: number): number {\n  return n * 2;\n}\n\nfunction main() {",
        )
        .replace("total([1, 2, 3]));", "total([1, 2, 3]), twice(4));");
    std::fs::write(dir.path().join("main.velt"), after).unwrap();
    let o = velt(dir.path(), &["run", "--release", "main.velt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "ONE,TWO,THREE 2 12 8\n");
    let (hits_after, stored_after) = last_report(dir.path());
    // The library's groups hit; only what the edit reaches is new.
    assert!(
        hits_after > 0 && hits_after > stored_after,
        "first build: stored={stored}; after the edit: hits={hits_after} stored={stored_after}"
    );
}
