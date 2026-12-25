//! An array's first view costs no block in the table of live views: the array and record views
//! share one map keyed by (array, view type) (std/lang/hooks/views_map.velt), where each array
//! used to get a block holding a map of its own views, inside the map by array: two blocks made at
//! its first view's conversion and freed at its last view's drop. Counted with the debug
//! runtime's block counts (`VELT_RC_STATS`, as map_lazy_storage.rs does), per round of a loop
//! that makes a fresh array held as `any` while another view lives (so the table never empties):
//!
//! - `none`: the array converted to its own type, no view;
//! - `one`, `two`: converted to one view type, or to another;
//! - `both`: converted to both, the two views alive at once.
//!
//! What a view costs differs between targets, but `one + two - both - none` cancels it all: the
//! array, its `any` and each view are counted on both sides. Only the table's blocks for the
//! array's first view are left, which `both` pays once and `one` and `two` once each: 2 blocks
//! per round with a map per array, none with one map for all.

use std::path::Path;
use std::process::Output;

mod no_window;
mod rc_stats;
mod test_dir;

/// The loop; `N` and `BODY` are replaced per run.
const PROGRAM: &str = r#"
function one(xs: (number | string)[]): number {
  let t = 0;
  for (const x of xs) {
    if (typeof x === "number") t += x;
  }
  return t;
}
function two(xs: (number | boolean)[]): number {
  let t = 0;
  for (const x of xs) {
    if (typeof x === "number") t += x;
  }
  return t;
}
function main() {
  const n = Math.min(Date.now(), 0) + N;
  const keep: any = [1, 2];
  const kept = keep as (number | string)[];
  let sum = kept.length;
  for (let i = 0; i < n; i++) {
    const held: any = [i, 1];
    BODY
  }
  console.log(sum > 0);
}
"#;

const NONE: &str = "const a = held as number[]; sum += a.length;";
const ONE: &str = "const a = held as (number | string)[]; sum += one(a);";
const TWO: &str = "const b = held as (number | boolean)[]; sum += two(b);";
const BOTH: &str =
    "const a = held as (number | string)[]; const b = held as (number | boolean)[]; \
                    sum += one(a) + two(b);";

fn text(what: &str, o: &Output) -> String {
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{what}: {out}\n{err}");
    out
}

/// The blocks allocated by the program with `body` at `n` rounds (a release build on the debug
/// runtime).
fn blocks_at(body: &str, n: u64) -> u64 {
    let dir = test_dir::TestDir::new();
    let source = PROGRAM
        .replace("+ N;", &format!("+ {n};"))
        .replace("BODY", body);
    std::fs::write(dir.path().join("views.velt"), source).unwrap();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let exe = dir
        .path()
        .join(format!("views{}", std::env::consts::EXE_SUFFIX));
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "views.velt", "-o"])
        .arg(&exe)
        .env("VELT_STD", &std)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_RC_STATS")
        .env_remove("VELT_DEBUG_ALLOC")
        .current_dir(dir.path())
        .output()
        .unwrap();
    text("build", &built);
    let ran = no_window::command(&exe)
        .env("VELT_RC_STATS", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(text("run", &ran), "true\n");
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let report = rc_stats::last_report(&stderr);
    let Some((allocated, freed)) = report.and_then(rc_stats::balance) else {
        panic!("no `rc stats` blocks report: {stderr}");
    };
    assert_eq!(allocated, freed, "{stderr}");
    report
        .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("blocks=")))
        .and_then(|b| b.split_once('/'))
        .and_then(|(a, _)| a.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("no `blocks=` count: {stderr}"))
}

/// Blocks per round of the program with `body`: between 1,000 and 2,000 rounds.
fn per_round(body: &str) -> f64 {
    (blocks_at(body, 2000) as f64 - blocks_at(body, 1000) as f64) / 1000.0
}

#[test]
fn an_arrays_first_view_makes_no_table_block() {
    // Only a debug runtime counts blocks.
    if !cfg!(debug_assertions) {
        return;
    }
    let [none, one, two, both] = [NONE, ONE, TWO, BOTH].map(per_round);
    let table = one + two - both - none;
    assert!(
        table.abs() < 0.5,
        "{table} table blocks per array's first view (none {none}, one {one}, two {two}, \
         both {both} blocks per round)"
    );
}
