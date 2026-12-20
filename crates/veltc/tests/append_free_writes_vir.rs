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
