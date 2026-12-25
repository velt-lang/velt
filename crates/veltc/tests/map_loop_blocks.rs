//! A `for...of` over a `Map` or a `Set` of a known type makes no block, whatever else the program
//! does (#6951). Its cursor stands in the loop's frame, but the cursor's type is one for the whole
//! program: glue that needs it counted put the cursor of every loop on the heap. A type that leads
//! to a map or a set and becomes an `any`, beside a `forEach` called on an `any`, made such glue.
//!
//! Counted with the debug runtime's block counts (`VELT_RC_STATS`): each loop is run 1,000 and
//! 2,000 times, and the difference is what the loops make.

use std::path::Path;

mod no_window;
mod rc_stats;
mod test_dir;

/// The loops; `BESIDE` is replaced by what becomes an `any`. The arguments are a loop and how many
/// times it runs.
const PROGRAM: &str = r#"
BESIDE
function count(list: any): i64 {
  let n: i64 = 0;
  list.forEach((_: any) => { n += 1; });
  return n;
}

const map = new Map<i32, i64>([[1, 10], [2, 20]]);
const set = new Set<i32>([1, 2, 3]);
const array: i64[] = [1, 2, 3, 4];

function values(): i64 {
  let sum: i64 = 0;
  for (const v of map.values()) sum += v;
  return sum;
}
function entries(): i64 {
  let sum: i64 = 0;
  for (const [, v] of map) sum += v + 1;
  return sum;
}
function members(): i64 {
  let sum: i64 = 0;
  for (const _ of set) sum += 1;
  return sum;
}
function elements(): i64 {
  let sum: i64 = 0;
  for (const v of array) sum += v;
  return sum;
}

const which = process.argv[2];
const times = Number(process.argv[3]);
let sum: i64 = 0;
for (let i = 0; i < times; i++) {
  if (which === "values") sum += values();
  else if (which === "map") sum += entries();
  else if (which === "set") sum += members();
  else sum += elements();
}
console.log(count([1, 2, 3]), given !== null, sum);
"#;

/// A field that is a function taking a `Set`.
const FIELD: &str = r#"type Props = { open: (keys: Set<string>) => bool };
const props: Props = { open: (keys) => keys.has("a") };
const given: any = props;"#;

/// A public getter that gives a `Map`.
const GETTER: &str = r#"class Scores {
  #all = new Map<string, number>([["a", 1]]);
  get all(): Map<string, number> { return this.#all; }
}
const given: any = new Scores();"#;

/// Each loop, and what one run of it adds to the sum.
const LOOPS: [(&str, u64); 4] = [("values", 30), ("map", 32), ("set", 3), ("array", 10)];

/// The blocks `exe` makes with the loop `which` run `times` times, each run adding `adds`.
fn blocks(exe: &Path, (which, adds): (&str, u64), times: u64) -> u64 {
    let out = no_window::command(exe)
        .args([which, &times.to_string()])
        .env("VELT_RC_STATS", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{which}: {err}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("3 true {}\n", adds * times),
        "{which}"
    );
    let report = rc_stats::last_report(&err).unwrap_or_else(|| panic!("no counts: {err}"));
    let (made, freed) = rc_stats::balance(report).expect("the counts of blocks");
    assert_eq!(made, freed, "{which}: {err}");
    made
}

/// Builds the program with `beside` and `args`, and counts each loop's blocks.
fn check(beside: &str, args: &[&str]) {
    // Only a debug runtime counts blocks.
    if !cfg!(debug_assertions) {
        return;
    }
    let dir = test_dir::TestDir::new();
    std::fs::write(
        dir.path().join("loops.velt"),
        PROGRAM.replace("BESIDE", beside),
    )
    .unwrap();
    let exe = dir
        .path()
        .join(format!("loops{}", std::env::consts::EXE_SUFFIX));
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .args(args)
        .args(["loops.velt", "-o"])
        .arg(&exe)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_BUILD_CACHE", "off")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "build {args:?}: {err}");
    let made = LOOPS.map(|l| (l.0, blocks(&exe, l, 2000) - blocks(&exe, l, 1000)));
    assert_eq!(
        made,
        LOOPS.map(|l| (l.0, 0)),
        "blocks made by 1,000 loops, {args:?}"
    );
}

const CRANELIFT: [&str; 3] = ["--release", "--backend", "cranelift"];

#[test]
fn loops_beside_a_field_that_takes_a_set_make_no_block() {
    check(FIELD, &[]);
}

#[test]
fn loops_beside_a_field_that_takes_a_set_make_no_block_in_release() {
    check(FIELD, &["--release"]);
}

#[test]
fn loops_beside_a_field_that_takes_a_set_make_no_block_with_cranelift() {
    check(FIELD, &CRANELIFT);
}

#[test]
fn loops_beside_a_getter_of_a_map_make_no_block() {
    check(GETTER, &[]);
}

#[test]
fn loops_beside_a_getter_of_a_map_make_no_block_in_release() {
    check(GETTER, &["--release"]);
}

#[test]
fn loops_beside_a_getter_of_a_map_make_no_block_with_cranelift() {
    check(GETTER, &CRANELIFT);
}
