//! A check by units goes over the program as often as a whole-program check does (velt_sema
//! `rounds`), also where the traps of the program's proxies throw: std's frozen type of a trap has
//! a variable for its errors, which a round without variables compared the trap with instead of with
//! what it stands for (`throws::checks`). Each trap counted as refused, and the check started over
//! once more: sigx's pages took 20 rounds for 12.

mod no_window;
mod test_dir;

use std::path::Path;

/// A generator whose `finally` reads a field of what may be a proxy, by a function that is also
/// held as a value: the check starts over without what such reads throw.
const PROGRAM: &str = r#"interface Row { n: number }
const quiet = { n: 1 } as Row;
const hooks: any = {
  read: (t: any, k: any) => {
    if (k === "n") throw new RangeError("read");
    return t[k];
  },
};
const loud = new Proxy(quiet, {
  get(t: any, k: any): any {
    return hooks.read(t, k);
  },
  set(t: any, k: any, v: any): boolean {
    if (k === "x") throw new TypeError("set");
    t[k] = v;
    return true;
  },
}) as Row;
let last = 0;
const keep: ((r: Row) => void)[] = [];
function note(r: Row): void {
  last = r.n;
}
keep.push(note);
function* each(rows: Row[]): Generator<number> {
  try {
    for (const r of rows) yield 1;
  } finally {
    note(quiet);
  }
}
for (const x of each([quiet])) console.log(x, last);
try {
  console.log(loud.n);
} catch (e) {
  console.log(String(e));
}
"#;

/// How many rounds the check of [`PROGRAM`] takes, whole or by units with std's unit in `disk`.
fn rounds(dir: &Path, disk: Option<&Path>) -> usize {
    std::fs::write(dir.join("main.velt"), PROGRAM).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env("VELT_UNITS", if disk.is_some() { "2" } else { "off" });
    if let Some(disk) = disk {
        cmd.env("VELT_UNITS_DISK", disk).env("VELT_UNITS_MAKE", "1");
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    // The totals: `round: <why> <ms> ms  x<count>`.
    let totals = said.rsplit("velt-sema: totals").next().unwrap_or("");
    (totals.lines().filter(|l| l.contains("  round: ")))
        .filter_map(|l| l.rsplit_once(" x")?.1.trim().parse::<usize>().ok())
        .sum()
}

#[test]
fn traps_that_throw_cost_a_check_by_units_no_round_more() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    // Makes the unit, which takes rounds of its own.
    rounds(dir.path(), Some(&disk));
    let (whole, units) = (rounds(dir.path(), None), rounds(dir.path(), Some(&disk)));
    assert!(whole > 3 && units <= whole, "{units} rounds, {whole} whole");
}
