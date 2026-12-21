//! An array's first view costs no block in the table of live views: the array and record views
//! share one map keyed by (array, view type) (std/lang/hooks/views_map.velt), where each array
//! used to get a block holding a map of its own views, inside the map by array: two blocks made at
//! its first view's conversion and freed at its last view's drop. Counted with the debug
//! runtime's block counts (`VELT_RC_STATS`, as map_lazy_storage.rs does): the blocks of a program
//! converting `n` fresh arrays to a view type while another view lives, at two `n`.

use std::path::Path;
use std::process::Output;

mod no_window;
mod rc_stats;
mod test_dir;

/// `N` fresh arrays held as `any`, each converted to a view type and read through it while the
/// view of another array lives (so the table never empties); `N` is replaced per run.
const PROGRAM: &str = r#"
function total(xs: (number | string)[]): number {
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
  let sum = 0;
  for (let i = 0; i < n; i++) {
    const held: any = [i, 1];
    sum += total(held as (number | string)[]);
  }
  console.log(sum + kept.length);
}
"#;

fn text(what: &str, o: &Output) -> String {
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{what}: {out}\n{err}");
    out
}

/// The blocks allocated by the program at `n` (a release build on the debug runtime).
fn blocks_at(n: u64) -> u64 {
    let dir = test_dir::TestDir::new();
    let source = PROGRAM.replace("+ N;", &format!("+ {n};"));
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
    // The sum of 0..n plus one per array, plus the kept view's length.
    assert_eq!(text("run", &ran), format!("{}\n", n * (n - 1) / 2 + n + 2));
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

#[test]
fn an_arrays_first_view_makes_no_table_block() {
    // Only a debug runtime counts blocks.
    if !cfg!(debug_assertions) {
        return;
    }
    let (small, large) = (blocks_at(1000), blocks_at(2000));
    // Counted blocks per round (the array, its view and the view's mirror): 12, against 14 with
    // the two blocks of the array's own map of views.
    let per_round = (large - small) as f64 / 1000.0;
    assert!(
        per_round <= 12.1,
        "{per_round} blocks per converted array ({small} at 1000, {large} at 2000)"
    );
}
