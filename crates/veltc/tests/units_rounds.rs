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

/// How many rounds the check of `program` takes (those named `of`, all with ""), whole or by units with std's unit in `disk`.
fn rounds(program: &str, of: &str, dir: &Path, disk: Option<&Path>) -> usize {
    rounds_by(&["check"], program, of, dir, disk)
}

/// [`rounds`] of the check that `velt <by> main.velt` makes.
fn rounds_by(by: &[&str], program: &str, of: &str, dir: &Path, disk: Option<&Path>) -> usize {
    std::fs::write(dir.join("main.velt"), program).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(by)
        .arg("main.velt")
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        // Each build checks, an unchanged program's too.
        .env("VELT_BUILD_STAMP", "off")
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
    (totals
        .lines()
        .filter(|l| l.contains(&format!("  round: {of}"))))
    .filter_map(|l| l.rsplit_once(" x")?.1.trim().parse::<usize>().ok())
    .sum()
}

/// [`rounds`] of `program`, whole and by units.
fn both(program: &str, of: &str) -> (usize, usize) {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    // Makes the unit, which takes rounds of its own.
    rounds(program, of, dir.path(), Some(&disk));
    let whole = rounds(program, of, dir.path(), None);
    (whole, rounds(program, of, dir.path(), Some(&disk)))
}

#[test]
fn traps_that_throw_cost_a_check_by_units_no_round_more() {
    let (whole, units) = both(PROGRAM, "");
    assert!(units <= whole, "{units} rounds, {whole} whole");
}

/// A program that writes to records and puts a type parameter's value into an `any`.
const RECORDS: &str = r#"function write(r: Record<string, number>): void {
  r["a"] = 1;
}
function boxed<T>(v: T): any {
  return v;
}
class Shape {
  n = 1;
}
write({});
"#;

/// The round that counts the writes a record that is a view of an object refuses.
const REFUSALS: &str = "record refusals";

/// A program's proxies make the text of a thrown value throw (std/lang/hooks/thrown.velt `thrownText`, whose
/// `catch` took nothing in std's unit): every program with a `Proxy` was checked twice by units.
#[test]
fn a_proxy_costs_a_check_by_units_no_round_more() {
    let program = r#"const p: any = new Proxy({ a: 1 } as any, {
  get(t: any, k: any): any {
    if (k === "b") throw new RangeError("no b");
    return t[k];
  },
});
console.log(p.a);
try {
  throw p;
} catch (e) {
  console.log(e.message);
}
"#;
    assert_eq!(both(program, ""), (1, 1));
    // A build checks more of std's functions (std/lang/hooks/any_record.velt `recordViewDeleteOneOrThrow`).
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    for unit in ["made", "from disk"] {
        let n = rounds_by(&["build"], program, "", dir.path(), Some(&disk));
        // The check that makes the unit takes rounds of its own.
        assert!(unit == "made" || n == 1, "{n} rounds");
    }
}

/// Whether a record may be a view of an object is asked of what the program gives its type
/// parameters, and of the classes that extend the ones it puts into an `any`: by units its walk
/// tells both (`throws::record_views`).
#[test]
fn a_view_of_an_object_as_a_record_is_told_as_in_a_whole_check() {
    // None, so no round for one.
    let none = format!("{RECORDS}console.log(boxed(1), boxed(new Shape()).n);\n");
    assert_eq!(both(&none, REFUSALS), (0, 0));
    for made in [
        "const rows: Record<string, number> = {};\nconsole.log(boxed(rows).a);\n",
        "class Taker extends Shape {\n  put(r: Record<string, number>): void {\n    write(r);\n  }\n}\n\
         const s: Shape = new Taker();\nconst a: any = s;\na.put({ a: 2 });\n",
    ] {
        let (whole, units) = both(&format!("{RECORDS}{made}"), REFUSALS);
        assert_eq!((whole, units), (1, 1), "{made}");
    }
}

/// Views the first round doesn't know of, and others only the round after that finds (#7578): two
/// rounds for them by units as whole, with std's unit made by that check, and with the one kept, each
/// time.
#[test]
fn views_that_need_a_round_each_get_it_by_units_too() {
    let program = include_str!("../../../tests/golden/lang/record_held_as_any_other_reads.velt");
    let late = "views known too late";
    let dir = test_dir::TestDir::new();
    let whole = rounds(program, late, dir.path(), None);
    assert_eq!(whole, 2);
    let disk = dir.path().join("units");
    for unit in ["fresh", "kept", "kept again"] {
        assert_eq!(
            rounds(program, late, dir.path(), Some(&disk)),
            whole,
            "{unit}"
        );
    }
}

/// `velt dev` keeps its check for the saves after it, and finds the views as early as another check
/// does: in the round that checks the bodies.
#[test]
fn velt_dev_finds_the_views_in_its_first_round() {
    let program = include_str!("../../../tests/golden/lang/any_view_spread.velt");
    let dir = test_dir::TestDir::new();
    for by in [&["check"][..], &["dev", "--host"]] {
        assert_eq!(rounds_by(by, program, "", dir.path(), None), 1, "{by:?}");
    }
}
