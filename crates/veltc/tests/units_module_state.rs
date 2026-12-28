//! The module state of a build by units with std's unit on disk (`VELT_UNITS=2` with
//! `VELT_UNITS_DISK`, velt_sema `units`, #2943): what the program's code reads and the modules
//! with live code hold, the same whether the check made std's unit or loaded it.

mod no_window;
mod test_dir;

use std::path::Path;

/// `velt build --emit vir` of `src` in `dir`: the VIR, by units with std's unit in `disk` when
/// `disk` is given, else whole-program.
fn vir(dir: &Path, src: &str, disk: Option<&Path>) -> String {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit", "vir", "main.velt"])
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_UNITS_FREEZE");
    match disk {
        Some(disk) => cmd
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", disk)
            .env("VELT_UNITS_MAKE", "1")
            .env("VELT_BUILD_CACHE", dir.join("cache-units")),
        None => cmd
            .env("VELT_UNITS", "off")
            .env_remove("VELT_UNITS_DISK")
            .env("VELT_BUILD_CACHE", dir.join("cache-off")),
    };
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The functions of VIR text, by name, sorted.
fn functions(vir: &str) -> Vec<&str> {
    let mut names: Vec<&str> = (vir.lines())
        .filter(|l| l.starts_with("fn#"))
        .filter_map(|l| l.split_once(' ')?.1.split_once('(').map(|(n, _)| n))
        .collect();
    names.sort();
    names
}

/// A program builds by units to the same functions, module state's included, whether its check
/// made std's unit or took it from disk. `Response`'s modules import one with state no live code
/// reads (the proxies the environment names); a check that made the unit initialized it and one
/// that took it from disk did not.
#[test]
fn a_build_from_std_s_unit_on_disk_is_the_one_that_made_it() {
    for src in [
        "function main() {
  console.log(new Response(null, { status: 200 }).status);
}
",
        "function main() {\n  sessionStorage.setItem(\"a\", \"b\");\n  console.log(sessionStorage.getItem(\"a\"));\n}\n",
    ] {
        let dir = test_dir::TestDir::new();
        let disk = dir.path().join("units");
        let made = vir(dir.path(), src, Some(&disk));
        let loaded = vir(dir.path(), src, Some(&disk));
        assert_eq!(functions(&made), functions(&loaded), "{src}");
    }
}

/// State the program's code reads is initialized by units as whole-program.
#[test]
fn a_build_by_units_initializes_the_state_the_program_reads() {
    let dir = test_dir::TestDir::new();
    let src = "function main() {\n  sessionStorage.setItem(\"a\", \"b\");\n  console.log(sessionStorage.getItem(\"a\"));\n}\n";
    let disk = dir.path().join("units");
    for units in [None, Some(disk.as_path()), Some(disk.as_path())] {
        assert!(
            vir(dir.path(), src, units).contains("_Gmodule_init("),
            "units: {units:?}"
        );
    }
}

/// std's own code uses `channel` as a value, which a module state slot holds; a program that
/// loads `velt/sync` but not that code has no such slot, whole-program or by units.
#[test]
fn a_build_by_units_has_no_state_of_std_code_the_program_does_not_reach() {
    let dir = test_dir::TestDir::new();
    let src = "import { channel } from \"velt/sync\";
async function main(): Promise<void> {
                 const c = channel<any>(1);
  await c.send(null);
                 console.log(await c.receive());
}
";
    let state = "_Gmodule_init(";
    assert!(
        !vir(dir.path(), src, None).contains(state),
        "the whole-program build has no module state"
    );
    let disk = dir.path().join("units");
    for round in ["std checked", "std's unit from disk"] {
        let units = vir(dir.path(), src, Some(&disk));
        assert!(
            !units.contains(state),
            "the build by units ({round}) initializes module state the program does not have"
        );
    }
}

/// A program builds by units to the same code, to the byte, whether its check made std's unit or
/// took it from disk: one that converts to `any`, whose code tests values for the counted classes
/// of std. Those were more from disk: the drop hooks of the modules the program doesn't load,
/// which such a program has no body of, counted as hooks that may keep their object.
#[test]
fn a_build_from_std_s_unit_on_disk_is_byte_for_byte_the_one_that_made_it() {
    for src in [
        "function f(x: any): number {
  return Number(x);
}
console.log(f(1), f(\"2\"));
",
        "function f(x: number): number;
function f(x: string): number;
function f(x: any): number {
  return Number(x);
}
console.log(f(1), f(\"2\"));
",
        "class Held {
  n = 1;
  [Symbol.dispose]() {
    kept.push(this);
  }
}
const kept: Held[] = [];
function main() {
  {
    using h = new Held();
  }
  const a: any = kept;
  console.log(kept.length, a.length);
}
",
    ] {
        let dir = test_dir::TestDir::new();
        let disk = dir.path().join("units");
        let made = vir(dir.path(), src, Some(&disk));
        let taken = vir(dir.path(), src, Some(&disk));
        let differ: Vec<_> = (made.lines().zip(taken.lines()))
            .filter(|(a, b)| a != b)
            .take(5)
            .collect();
        assert!(made == taken, "{src}: {differ:#?}");
    }
}

/// A lock's callback that is a function value (lock_callback_trap_errors.velt, whose program
/// has no module state): it builds by units as whole-program. The program links std modules
/// with state that none of its code reaches, which the lock's check must not count as its own.
#[test]
fn a_build_by_units_counts_only_reached_state_against_a_lock_callback() {
    let dir = test_dir::TestDir::new();
    let src = include_str!("../../../tests/golden/std/lock_callback_trap_errors.velt");
    let disk = dir.path().join("units");
    for units in [None, Some(disk.as_path()), Some(disk.as_path())] {
        vir(dir.path(), src, units);
    }
}

/// What a build of `src` says, by units with std's unit in `disk` when it is given.
fn refusals(dir: &Path, src: &str, disk: Option<&Path>) -> String {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit", "vir", "main.velt"])
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_BUILD_STAMP", "off");
    match disk {
        Some(disk) => cmd
            .env("VELT_UNITS", "2")
            .env("VELT_UNITS_DISK", disk)
            .env("VELT_UNITS_MAKE", "1"),
        None => cmd.env("VELT_UNITS", "off").env_remove("VELT_UNITS_DISK"),
    };
    let out = cmd.output().unwrap();
    // Without what a check by units tells of the unit.
    let said = String::from_utf8_lossy(&out.stderr);
    let lines = said.lines().filter(|l| !l.starts_with("velt-units:"));
    let said = lines.collect::<Vec<_>>().join("\n");
    let refused = said.contains("may use module state");
    assert_eq!(out.status.success(), !refused, "{src}\n{said}");
    said
}

/// A build by units looks only at the std code the program has, and refuses the same callbacks under
/// a lock as a whole-program one, with the same words: those that reach module state themselves,
/// through a function of std that calls them back or writes their text, also from an `any`, or in std's
/// own state.
#[test]
fn a_build_by_units_refuses_the_same_callbacks_under_a_lock() {
    let program = |body: &str| {
        format!(
            "export {{}};
let count = 0;
function bump(): void {{ count += 1; }}
class T {{ toString(): string {{ bump(); return \"t\"; }} }}
class J {{ toJSON(): string {{ bump(); return \"j\"; }} }}
const m = new Mutex<number>(1);
function main() {{
  {body}
  console.log(count);
}}
main();
"
        )
    };
    let refused = [
        "m.with((v) => { [1, 2].forEach((x) => { bump(); }); });",
        "const xs: any = [1, 2]; m.with((v) => { xs.forEach((x: any) => { bump(); }); });",
        "const by = (a: number, b: number): number => { bump(); return a - b; };
  m.with((v) => { [3, 1].sort(by); });",
        "m.with((v) => { console.log(`${new T()}`); });",
        "const t: any = new T(); m.with((v) => { console.log(`${t}`); });",
        "m.with((v) => { console.log(JSON.stringify([new J()])); });",
        "m.with((v) => { performance.clearMarks(); });",
    ];
    // The state is touched outside of the lock only, by std's `forEach` and in std's own.
    let allowed = [
        "m.with((v) => { console.log([1, 2].map((x) => x + 1).join()); });",
        "[1, 2].forEach((x) => { bump(); }); performance.clearMarks();
  m.with((v) => { console.log([1, 2].map((x) => x + 1).join(), performance.now() > 0); });",
    ];
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let all = (refused.iter().map(|b| (b, true))).chain(allowed.iter().map(|b| (b, false)));
    for (body, refuses) in all {
        let src = program(body);
        let whole = refusals(dir.path(), &src, None);
        assert_eq!(
            whole.contains("may use module state"),
            refuses,
            "{body}\n{whole}"
        );
        assert_eq!(whole, refusals(dir.path(), &src, Some(&disk)), "{body}");
    }
}
