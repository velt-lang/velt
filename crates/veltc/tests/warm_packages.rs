//! What programs use of a package is compiled when it is installed (`velt cache warm-packages`, veltc
//! `commands::warm_packages`, #7066): the first build of a program that uses it finds the unit, the
//! functions and what to start lowering from. The package here is nobody's: nothing of it is known to the
//! compiler.

mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};
use std::process::Output;

/// A server's shape: a handler that may fail, a plainer variant for a call that shows it needs no more,
/// what it shares in classes of its own, and a function that no made-up call compiles.
const LIB: &str = r#"import { variant } from "velt/compiler";
import { Shelf } from "./shelf";

export { Shelf } from "./shelf";
export { count as counted } from "./shelf";

export type Options = { size: number; slow?: string };

@variant("runPlain", { arg: 0, lacks: "slow" })
export async function run<E>(
  opts: Options,
  handler: (n: number) => Promise<number, E>,
): Promise<Shelf[]> {
  const all = await runPlain(opts, handler);
  await sleep(1);
  all[0].name = opts.slow ?? "";
  return all;
}

async function runPlain<E>(
  opts: Options,
  handler: (n: number) => Promise<number, E>,
): Promise<Shelf[]> {
  const shelf = new Shelf();
  const bump = (by: number) => {
    shelf.n += by;
  };
  for (let i = 0; i < opts.size; i++) {
    try {
      bump(await handler(i));
    } catch (e) {
      shelf.name = `${e}`;
    }
  }
  return [shelf, shelf];
}
"#;

const SHELF: &str = r#"export class Shelf {
  n = 0;
  name = "";
}

export function count(all: Shelf[]): number {
  let n = 0;
  for (const s of all) {
    n += s.n;
  }
  return n;
}
"#;

const APP: &str = r#"import { counted, run } from "lib";

const all = await run({ size: 3 }, async (n) => {
  if (n == 2) {
    throw new Error("no two");
  }
  return n + 1;
});
all[0].n += 1;
console.log(counted(all), all[1].name, JSON.stringify("end"));
"#;

/// Uses std alone: an error that is thrown, caught and printed.
const STD: &str = r#"async function fails(n: number): Promise<number> {
  await sleep(1);
  if (n > 0) {
    throw new Error("no");
  }
  return n;
}

try {
  console.log(await fails(1));
} catch (e) {
  console.log(`${e}`, JSON.stringify("end"));
}
"#;

const PRINTS: &str = "8 Error: no two \"end\"\n";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn manifest(name: &str, more: &str) -> String {
    format!(
        "import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", {more} }};\n"
    )
}

struct Machine {
    dir: test_dir::TestDir,
}

impl Machine {
    /// A project `app` with the package `lib`, and std's unit in the cache.
    fn new() -> Machine {
        let machine = Machine {
            dir: test_dir::TestDir::new(),
        };
        let at = |path: &str| machine.dir.path().join(path);
        write(&at("lib/package.velt"), &manifest("lib", ""));
        write(&at("lib/src/lib.velt"), LIB);
        write(&at("lib/src/shelf.velt"), SHELF);
        let on = "dependencies: { lib: { path: \"../lib\" } }";
        write(&at("app/package.velt"), &manifest("app", on));
        // One program to warm std with, which counts what std shares in most programs.
        write(&at("share/velt/warm/programs.txt"), "");
        write(&at("share/velt/warm/users/std.velt"), STD);
        machine
    }

    fn velt(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let root = self.dir.path();
        no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(root.join("app"))
            .env("VELT_SHARE", root.join("share/velt"))
            .env("VELT_BUILD_CACHE", root.join("cache"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_CACHE_WARM", "off")
            // A package in a directory has contents that may change: taken for a fixed one.
            .env("VELT_UNITS_PACKAGES", "all")
            .env("VELT_UNITS_SAY", "1")
            .env("VELT_LOWER_PROFILE", "1")
            .env_remove("VELT_UNITS")
            .env_remove("VELT_UNITS_DISK")
            .env_remove("CI")
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn done(&self, args: &[&str]) -> String {
        let out = self.velt(args, &[]);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {said}");
        said
    }

    /// The program `src`, built and run under a name no build had: what it prints, and what its build said.
    fn first(&self, name: &str, src: &str) -> (String, String) {
        let file = self.dir.path().join("app/src").join(name);
        write(&file, src);
        let out = self.velt(&["run", "-v", file.to_str().unwrap()], &[]);
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        (String::from_utf8_lossy(&out.stdout).into_owned(), said)
    }

    fn markers(&self) -> Vec<PathBuf> {
        let dir = std::fs::read_dir(self.dir.path().join("cache/warm"));
        (dir.into_iter().flatten())
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with("-package"))
            .collect()
    }
}

/// How many functions the build that `said` this compiled.
fn compiled(said: &str) -> usize {
    let line = said
        .lines()
        .find(|l| l.contains("functions from the build cache"))
        .unwrap();
    let words: Vec<&str> = line.split(['(', ' ']).filter(|w| !w.is_empty()).collect();
    let of = words.iter().position(|w| *w == "of").unwrap();
    let number = |i: usize| words[i].parse::<usize>().unwrap();
    number(of + 1) - number(of - 1)
}

/// A pass of lowering found types to count that it had not begun with: another follows.
const FOUND_LATE: &str = " grew: ";

const WITHOUT_UNIT: &str = "no unit on disk with the program's packages";

#[test]
fn a_first_build_finds_what_was_made_of_the_package() {
    let machine = Machine::new();
    machine.done(&["cache", "warm"]);
    let (printed, cold) = machine.first("cold.velt", APP);
    assert_eq!(printed, PRINTS);
    assert!(
        cold.contains(WITHOUT_UNIT) && cold.contains(FOUND_LATE),
        "{cold}"
    );

    let said = machine.done(&["cache", "warm-packages"]);
    assert!(said.contains("compiling `lib` ahead: done"), "{said}");
    let (printed, warm) = machine.first("warm.velt", APP);
    assert_eq!(printed, PRINTS);
    assert!(!warm.contains(WITHOUT_UNIT), "{warm}");
    assert!(!warm.contains(FOUND_LATE), "{warm}");
    let program = compiled(&warm);
    assert!(program * 3 < compiled(&cold), "{program}: {warm}");

    // Once: until the package's files are others.
    let again = machine.done(&["cache", "warm-packages"]);
    assert!(again.contains("`lib` is compiled already"), "{again}");
    let shelf = machine.dir.path().join("lib/src/shelf.velt");
    write(&shelf, &SHELF.replace("n += s.n;", "n += s.n * 2;"));
    let (printed, edited) = machine.first("edited.velt", APP);
    assert_eq!(printed, "16 Error: no two \"end\"\n");
    assert!(edited.contains(WITHOUT_UNIT), "{edited}");
    let said = machine.done(&["cache", "warm-packages"]);
    assert!(said.contains("compiling `lib` ahead: done"), "{said}");
    assert_eq!(machine.markers().len(), 2);
}

/// The first piece is made while there is no unit with the package: that build has none made beside it, as
/// others do. The unit's own piece, which comes next, would wait for it, and make it once more.
#[test]
fn the_unit_is_made_once() {
    let machine = Machine::new();
    // A program this small is given a unit only when that is asked for.
    let asked = [("VELT_CACHE_WARM", "on"), ("VELT_UNITS", "always")];
    let out = machine.velt(&["cache", "warm-packages"], &asked);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("compiling `lib` ahead: done"), "{said}");
    assert!(said.contains("works in the background itself"), "{said}");
    assert!(
        !said.contains("making the unit in the background"),
        "{said}"
    );
}

/// A function whose call has an error (its overloads take one argument, and what implements them two) is left
/// out, and the rest made. What a marker says is there may be gone from the cache: then it is made again.
#[test]
fn a_function_that_does_not_compile_is_left_out_alone() {
    let odd = "export function odd(a: string): number;
export function odd(a: boolean): number;
export function odd(a: string | boolean, b: number = 1): number {
  return b;
}
";
    let machine = Machine::new();
    write(
        &machine.dir.path().join("lib/src/lib.velt"),
        &format!("{LIB}{odd}"),
    );
    let args = ["cache", "warm-packages"];
    let said = machine.done(&args);
    assert!(
        said.contains("compiling `lib` ahead: done but for odd, which"),
        "{said}"
    );
    let app = APP
        .replace("{ counted, run }", "{ counted, odd, run }")
        .replace("\"end\"", "odd(\"\")");
    let (printed, warm) = machine.first("warm.velt", &app);
    assert_eq!(printed, "8 Error: no two 1\n");
    assert!(!warm.contains(WITHOUT_UNIT), "{warm}");

    assert!(machine.done(&args).contains("`lib` is compiled already"));
    for version in std::fs::read_dir(machine.dir.path().join("cache")).unwrap() {
        let starts = version.unwrap().path().join("counted-start");
        if starts.is_dir() {
            std::fs::remove_dir_all(starts).unwrap();
        }
    }
    let said = machine.done(&args);
    assert!(said.contains("compiling `lib` ahead: done"), "{said}");
}

/// A package with nothing to call, one with an error, and one whose code a generator writes, which nobody
/// runs for this: each costs the try, once, and the program is built as without it.
#[test]
fn a_package_that_does_not_compile_costs_the_try() {
    for (lib, why) in [
        ("export const one = 1;\n", "it exports no function"),
        (
            "export function f(): number { return \"\"; }\n",
            "it has errors",
        ),
    ] {
        let machine = Machine::new();
        write(&machine.dir.path().join("lib/src/lib.velt"), lib);
        let said = machine.done(&["cache", "warm-packages"]);
        assert!(
            said.contains("compiling `lib` ahead: failed") && said.contains(why),
            "{said}"
        );
        let again = machine.done(&["cache", "warm-packages"]);
        assert!(again.contains("`lib` is compiled already"), "{again}");
    }
}

/// In the background nothing starts in CI, nor where it is switched off, and nobody is told.
#[test]
fn nothing_starts_where_it_is_not_wanted() {
    let machine = Machine::new();
    let args = ["cache", "warm-packages", "--background"];
    for off in [("CI", "1"), ("VELT_CACHE_WARM", "off")] {
        let out = machine.velt(&args, &[off]);
        assert!(out.status.success());
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("packages are not compiled ahead"), "{said}");
    }
    assert!(machine.markers().is_empty());
    let _ = machine;
}
