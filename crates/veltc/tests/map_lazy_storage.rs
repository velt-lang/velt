//! A `Map` that never renumbers its entries allocates no insertion-order breakpoints: its two
//! breakpoint arrays (`seqPos`, `seqOff`) are made by the first renumbering that needs one
//! (std/lang/map/order.velt), so an empty map, and an empty null-prototype record
//! (`Object.create(null)`, the record and such a map), allocate two arrays fewer. Counted with
//! the debug runtime's block counts (`VELT_RC_STATS`, as heap_hooks.rs does): the blocks of a
//! program making `n` empty maps and `n` empty records, at two `n`.

use std::path::Path;
use std::process::Output;

mod no_window;
mod rc_stats;
mod test_dir;

/// Empty maps and records, `N` of each, kept until the end; `N` is replaced per run.
const PROGRAM: &str = r#"
function main() {
  const n = Math.min(Date.now(), 0) + N;
  const maps: Map<string, number>[] = [];
  const records: Record<string, number>[] = [];
  for (let i = 0; i < n; i++) {
    maps.push(new Map<string, number>());
    records.push(Object.create(null));
  }
  let size = 0;
  for (const m of maps) {
    size += m.size;
  }
  for (const r of records) {
    size += Object.keys(r).length;
  }
  console.log(maps.length + records.length, size);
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
    std::fs::write(dir.path().join("empty_maps.velt"), source).unwrap();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let exe = dir
        .path()
        .join(format!("empty_maps{}", std::env::consts::EXE_SUFFIX));
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "empty_maps.velt", "-o"])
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
    assert_eq!(text("run", &ran), format!("{} 0\n", 2 * n));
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
fn an_empty_map_allocates_no_breakpoints() {
    // Only a debug runtime counts blocks.
    if !cfg!(debug_assertions) {
        return;
    }
    let (small, large) = (blocks_at(1000), blocks_at(2000));
    // Counted blocks per empty map and empty record together: 5, against 9 with the two
    // breakpoint arrays made with every map. The two holder arrays grow by doubling: a few blocks
    // more at the larger `n`.
    let per_pair = (large - small) as f64 / 1000.0;
    assert!(
        per_pair <= 5.1,
        "{per_pair} blocks per empty map and record ({small} at 1000, {large} at 2000)"
    );
}
