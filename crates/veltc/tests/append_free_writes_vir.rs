//! A write into an array a function made, at an index the iteration has just read at, keeps no
//! bounds check and no append path in a release build (fannkuch-redux's flips, #4037's cost):
//! the read's check proves the index below the length, and the length stays at least that
//! through the appends other writes may make.
//!
//! The check: in the release VIR, no function names the location of either write of the swap
//! (its panic report), while the reads keep theirs.

mod no_window;
mod test_dir;

const PROGRAM: &str = r#"function flips(n: i64): i64 {
  const perm: i64[] = [];
  for (let i = 0; i < n; i++) {
    perm.push(n - 1 - i);
  }
  let lo = 0;
  let hi = perm[0];
  while (lo < hi) {
    const t = perm[lo];
    perm[lo] = perm[hi];
    perm[hi] = t;
    lo++;
    hi--;
  }
  return perm[0] * 100 + perm[n - 1];
}

function main(): void {
  let n: i64 = 0;
  for (let i = 0; i < 7; i++) {
    n += 1;
  }
  console.log(flips(n));
}
"#;

/// The swap's writes `perm[lo] = …` and `perm[hi] = …` in [`PROGRAM`].
const WRITES: [&str; 2] = ["main.velt:10:5\"", "main.velt:11:5\""];
/// The swap's read `perm[hi]`.
const READ: &str = "main.velt:10:16\"";

fn run(src: &str, args: &[&str]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg("main.velt")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Whether a function body of `vir` names the static that ends with `location`, or the location
/// record after it (what a panic report is given).
fn used(vir: &str, location: &str) -> bool {
    let Some(line) = (vir.lines()).find(|l| l.starts_with("static#") && l.ends_with(location))
    else {
        return false;
    };
    let n: u32 = line["static#".len()..]
        .split(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap();
    let names = [format!("static#{n}"), format!("static#{}", n + 1)];
    vir.lines().filter(|l| !l.starts_with("static#")).any(|l| {
        l.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .any(|w| names.iter().any(|s| s == w))
    })
}

#[test]
fn a_write_where_the_iteration_read_keeps_no_check() {
    let vir = run(PROGRAM, &["build", "--release", "--emit", "vir"]);
    assert!(used(&vir, READ), "the read's check is gone too:\n{vir}");
    for w in WRITES {
        assert!(!used(&vir, w), "the write at {w} keeps its check:\n{vir}");
    }
    // Reversed 6..0 in place up to the first element (6): 0..6 then.
    assert_eq!(run(PROGRAM, &["run", "--release"]).trim(), "6");
}

/// Every write is where the loop has just read, or below the length `new Array(n)` gave.
const FILLED: &str = r#"import { noInline } from "velt/compiler";

@noInline
function settle(rounds: number): number {
  const n = 100;
  const xs = new Array<number>(n).fill(0);
  const ys = new Array<number>(n).fill(0);
  for (let i = 0; i < n; i++) {
    xs[i] = (i % 10) * 0.1;
    ys[i] = 1 + (i % 7) * 0.25;
  }
  for (let r = 0; r < rounds; r++) {
    for (let i = 0; i < n; i++) {
      const x = xs[i] + ys[i] * 0.5;
      xs[i] = x;
      ys[i] = -x;
    }
  }
  let sum: number = 0;
  for (let i = 0; i < n; i++) {
    sum += xs[i] - ys[i];
  }
  return sum;
}

function main(): void {
  console.log(settle(3).toFixed(3));
}
main();
"#;

/// A function whose every append turns out unneeded has its arrays split into locals like one that
/// keeps some: their pointers and lengths are in registers, not read from the frame each time (half
/// again the instructions of bench/structs/particles_flat with Cranelift).
#[test]
fn arrays_without_an_append_left_are_split_into_locals() {
    let vir = run(FILLED, &["build", "--release", "--emit", "vir"]);
    let array = (vir.lines())
        .find_map(|l| l.strip_prefix("agg#")?.split_once(" T[] "))
        .map(|(n, _)| format!(": agg#{n}"))
        .expect("the layout of an array");
    let body: Vec<&str> = (vir.lines())
        .skip_while(|l| !(l.starts_with("fn#") && l.contains("settle")))
        .take_while(|l| *l != "}")
        .collect();
    assert!(!body.is_empty(), "no `settle`:\n{vir}");
    let whole = |l: &&&str| l.split(" //").next().is_some_and(|l| l.ends_with(&array));
    let kept: Vec<_> = body.iter().filter(whole).collect();
    assert!(kept.is_empty(), "{kept:?}:\n{}", body.join("\n"));
}
