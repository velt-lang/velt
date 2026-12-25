//! `numrep` from the command line: `velt build --report numbers` names the `number` variables
//! in loops that stay doubles, and debug builds store bounded `number` counters as integers
//! too (#539).

mod no_window;
mod test_dir;

/// `velt build main.velt <args>` of `src`: (stdout, stderr).
fn build(src: &str, args: &[&str]) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt"])
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    (String::from_utf8_lossy(&out.stdout).into_owned(), stderr)
}

const LOOPS: &str = "
function main() {
  const xs: number[] = [0.5, 1.5, 2.5];
  let total = 0.0;
  let count = 0.0;
  for (let k = 0.0; k < 3.0; k++) {
    total += xs[k];
    count = count + 1;
  }
  let h = 0.0;
  for (let i = 0; i < 10; i++) {
    h = h / 2 + i;
  }
  console.log(total, count, h);
}
";

#[test]
fn report_names_the_doubles_and_why() {
    for mode in [
        &["--report", "numbers"][..],
        &["--release", "--report", "numbers"],
    ] {
        let (_, stderr) = build(LOOPS, &[&["--emit", "vir"], mode].concat());
        assert!(
            stderr.contains("numbers: 2 `number` variables in loops stay doubles"),
            "{stderr}"
        );
        assert!(
            stderr.contains("`total`: it may hold a fraction"),
            "{stderr}"
        );
        assert!(stderr.contains("`h`: it may hold a fraction"), "{stderr}");
        // Nothing compares `count`, but it counts the iterations of a bounded loop.
        assert!(!stderr.contains("`count`"), "{stderr}");
        assert!(
            stderr.contains("main.velt:7:5: `total`"),
            "locations: {stderr}"
        );
        // `k` is whole and bounded by the loop test: an integer.
        assert!(!stderr.contains("`k`"), "{stderr}");
    }
}

/// `hits` is counted up under a condition in loops nothing bounds below 2^53 and read after them;
/// `seen` is also read in them.
const BY_ONE: &str = "
import { args } from \"velt/process\";
function main() {
  const xs = args();
  let hits = 0;
  let seen = 0;
  let twice = 0.5;
  for (let pass = 0; pass < 40; pass++) {
    for (const x of xs) {
      if (x === \"hit\") {
        hits += 1;
      }
      if (x === \"seen\") {
        seen += 1;
      }
      twice = twice / 2 + seen;
    }
  }
  console.log(hits, seen, twice);
}
";

#[test]
fn a_counter_by_one_is_an_integer_in_release_builds() {
    let (_, stderr) = build(
        BY_ONE,
        &["--emit", "vir", "--release", "--report", "numbers"],
    );
    assert!(!stderr.contains("`hits`"), "{stderr}");
    assert!(
        stderr.contains("`seen`: it may reach"),
        "a counter read in its loop: {stderr}"
    );
}

#[test]
fn debug_builds_keep_bounded_number_counters_in_integers() {
    let (vir, _) = build(LOOPS, &["--emit", "vir"]);
    let main = vir
        .split("\nfn#")
        .find(|f| f.contains("_V4main()"))
        .expect("main in the VIR");
    assert!(main.contains("// k\n") || main.contains("// k"), "{main}");
    for line in main.lines().filter(|l| l.trim_end().ends_with("// k")) {
        assert!(
            line.contains(": i32") || line.contains(": i64"),
            "the counter `k` is an integer in debug builds too: {line}"
        );
    }
    // Indexing with it needs no `floatIndex` call.
    assert!(!main.contains("floatIndex"), "{main}");
}

/// Loops that run their index to a length inclusive (`i <= xs.length`, `i < xs.length + 1`, the
/// shape of a DP table's rows) over an array, two typed arrays and a string. Every length is
/// enforced below 2^52 (arrays and typed arrays) or 2^31 (strings), so each index counts in
/// integers (#1572). The lengths are only known at run time.
const INCLUSIVE: &str = "
function sums(xs: number[], b: Uint8Array, f: Float64Array, s: string): number {
  let t = 0;
  for (let i = 0; i <= xs.length; i++) { t = t + (i & 1); }
  for (let j = 1; j < b.length + 1; j++) { t = t + (j & 1); }
  for (let k = 0; k <= f.length; k++) { t = t + (k & 1); }
  for (let m = 0; m <= s.length; m++) { t = t + (m & 1); }
  return t;
}
function main() {
  const n = process.argv.length * 10;
  const xs: number[] = [];
  for (let q = 0; q < 3; q++) { xs.push(q); }
  console.log(sums(xs, new Uint8Array(n), new Float64Array(n), \"ab\".repeat(n)));
}
";

#[test]
fn an_index_up_to_a_length_inclusive_counts_in_integers() {
    let (_, stderr) = build(
        INCLUSIVE,
        &["--release", "--report", "numbers", "--emit", "vir"],
    );
    for index in ["`i`", "`j`", "`k`", "`m`"] {
        assert!(!stderr.contains(index), "{index} stays a double: {stderr}");
    }
}

#[test]
fn a_double_index_below_2_63_converts_signed() {
    // An index that stays a double (computed from a `number[]` of fractions) goes through std's
    // `floatIndex`, inlined: below 2^63 it converts as a signed number (one instruction), where
    // the unsigned conversion up to 2^64 takes about ten; the test of 2^63 is that path's.
    let src = "
function main() {
  const xs: number[] = [10, 20, 30];
  const at: number[] = [2.5, 0.5, 1.5];
  let t = 0;
  for (let k = 0; k < at.length; k++) { t = t + xs[at[k] - 0.5]; }
  console.log(t);
}
";
    let (vir, _) = build(src, &["--release", "--emit", "vir"]);
    // `, 9.22…e18`: not the `-9.22…e18` of a signed conversion elsewhere.
    assert!(
        vir.contains(", 9.223372036854776e18_f64"),
        "no test of 2^63: {vir}"
    );
    // The message for an index it refuses is made in a function of its own, not at every index,
    // where it kept a helper that reads a few elements too big to be inlined (#6182).
    let refuses = |l: &str| l.contains("call fn#") && l.contains("refuseIndex");
    assert!(vir.lines().any(refuses), "no call of `refuseIndex`: {vir}");
}

/// A helper that reads elements at a `number` index, called from a loop to a count known only at
/// run time.
const HELPERS: &str = "
struct Vec3 { x: f32; y: f32; z: f32 }
function load(xs: f32[], i: number): Vec3 {
  return { x: xs[i], y: xs[i + 1], z: xs[i + 2] };
}
function sum(xs: f32[], ys: f32[], n: number): f32 {
  let s: f32 = 0;
  for (let i = 0; i < n; i++) {
    const a = load(xs, i * 3);
    const b = load(ys, i * 3);
    s = s + a.x * b.x + a.y * b.y + a.z * b.z;
  }
  return s;
}
const n = Number(process.argv[2] ?? \"4\");
const xs = new Array<f32>(12).fill(1.5);
console.log(sum(xs, xs, n) as f64, sum(xs, xs, n / 2) as f64);
";

#[test]
fn helpers_with_a_number_index_are_inlined_without_a_test_for_nan() {
    // `i * 3` is whole, but nothing bounds it: each index tested it for NaN once `load` was
    // inlined (#6182).
    let (vir, _) = build(HELPERS, &["--release", "--emit", "vir"]);
    assert!(!vir.contains("_V4load("), "`load` stays a call: {vir}");
    let nan = (vir.lines()).filter(|l| {
        let test = l.split_once("= eq ").and_then(|(_, t)| t.split_once(", "));
        test.is_some_and(|(a, b)| a == b && a.starts_with('_'))
    });
    assert_eq!(nan.count(), 0, "an index is tested for NaN: {vir}");
}
