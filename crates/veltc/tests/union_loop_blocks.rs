//! `for (const c of kids)` over a union narrowed to two kinds of list (`Here[] | Kid[]` after
//! `Array.isArray`) reads the list the union holds (velt_sema `body/for_union.rs`): a walk takes no
//! block, and one that keeps its items takes what the loop by position takes (#8403). Counted with
//! the debug runtime's block counts (`VELT_RC_STATS`), debug and `--release`, as the difference
//! between 1,000 and 2,000 calls of each.
//!
//! So are an item read through a field that holds such a list, and a tuple read as a list of a
//! union: its length is known by its type and takes no block.

use std::path::Path;
use std::process::Output;

mod no_window;
mod rc_stats;
mod test_dir;

const PROGRAM: &str = r#"
class Held {}
struct Placed { readonly id: i32; readonly turn: i32; readonly held: Held | null; }
type Here = Placed | string | i64 | f64 | boolean | null | undefined;
type Kid = Here | Here[] | Kid[];
function keep(kids: Kid): i64 {
  const inside: Kid[] = [];
  if (Array.isArray(kids)) { for (const c of kids) { inside.push(c); } }
  return inside.length;
}
function keepIndexed(kids: Kid): i64 {
  const inside: Kid[] = [];
  if (Array.isArray(kids)) { for (let i: i64 = 0; i < kids.length; i++) { inside.push(kids[i]); } }
  return inside.length;
}
function walk(kids: Kid): i64 {
  let n: i64 = 0;
  if (Array.isArray(kids)) { for (const c of kids) { n += typeof c === "string" ? 2 : 1; } }
  return n;
}
class Box { kids: Kid = null; }
function field(b: Box): i64 {
  let n: i64 = 0;
  if (Array.isArray(b.kids)) { for (let i: i64 = 0; i < b.kids.length; i++) { n += typeof b.kids[i] === "string" ? 2 : 1; } }
  return n;
}
type Part = string | f64 | bool | null;
function parts(given: string | (readonly Part[]) | null, least: i64): i64 {
  if (!Array.isArray(given)) { return 0; }
  let n: i64 = 0;
  for (let i: i64 = 0; i < least; i++) { n += given.length as i64; }
  return n / (least > 0 ? least : 1);
}
function main() {
  const pair: [string, f64] = ["user", 7.0];
  const one: Placed = { id: 1, turn: 1, held: null };
  const two: Kid = [one, one];
  const box = new Box();
  box.kids = two;
  const way = process.argv[2];
  const calls = Number(process.argv[3]);
  let n: i64 = 0;
  for (let i = 0; i < calls; i++) {
    n += way === "keep" ? keep(two) : way === "walk" ? walk(two) : way === "field" ? field(box)
      : way === "length" ? parts(pair, 1) : way === "lengths" ? parts(pair, 5) : keepIndexed(two);
  }
  console.log(n);
}
"#;

fn text(what: &str, o: &Output) -> String {
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{what}: {out}\n{err}");
    out
}

/// The blocks `exe` allocates for `calls` calls of `way`, all given back.
fn blocks(exe: &Path, way: &str, calls: u64) -> u64 {
    let ran = no_window::command(exe)
        .args([way, &calls.to_string()])
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    assert_eq!(text(way, &ran), format!("{}\n", 2 * calls));
    let stderr = String::from_utf8_lossy(&ran.stderr);
    let Some((allocated, freed)) = rc_stats::last_report(&stderr).and_then(rc_stats::balance)
    else {
        panic!("no `rc stats` blocks report: {stderr}");
    };
    assert_eq!(allocated, freed, "{way}: {stderr}");
    (stderr.split_whitespace())
        .filter_map(|w| w.strip_prefix("blocks=")?.split_once('/')?.0.parse().ok())
        .next_back()
        .unwrap_or_else(|| panic!("no `blocks=` count: {stderr}"))
}

#[test]
fn a_loop_over_a_union_of_lists_makes_no_list() {
    // Only a debug runtime counts blocks.
    if !cfg!(debug_assertions) {
        return;
    }
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("union_loop.velt"), PROGRAM).unwrap();
    for mode in [&[][..], &["--release"]] {
        let exe = (dir.path()).join(format!("union_loop{}", std::env::consts::EXE_SUFFIX));
        let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "union_loop.velt", "-o"])
            .arg(&exe)
            .args(mode)
            .env(
                "VELT_STD",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
            )
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_RC_STATS")
            .env_remove("VELT_DEBUG_ALLOC")
            .current_dir(dir.path())
            .output()
            .unwrap();
        text("build", &built);
        let more = |way: &str| blocks(&exe, way, 2000) - blocks(&exe, way, 1000);
        assert_eq!(more("walk"), 0, "{mode:?}: a walk takes blocks");
        assert_eq!(
            more("field"),
            0,
            "{mode:?}: an item of a field takes blocks"
        );
        assert_eq!(
            more("lengths"),
            more("length"),
            "{mode:?}: a tuple's length"
        );
        assert_eq!(more("keep"), more("indexed"), "{mode:?}: items kept");
    }
}
