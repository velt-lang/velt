//! A program with a package, run whole and with the package in std's unit, for the tests of both.

// Each test file uses a part.
#![allow(dead_code)]

use std::path::Path;

use crate::{no_window, test_dir};

// What a package's code says is tested over a unit made and over one loaded from disk: the second has
// only what was saved of it (`check_programs`).

pub const LIB: &str = r#"import { helper } from "./helper";

export class Box {
  n = 0;
}

declare const __NAME__: string;

export function named(): string {
  return __NAME__ + helper(1);
}

/** Counts in a variable of its own: the closure stays on the task that made it. */
export function counter(): () => Promise<number> {
  const box = new Box();
  return async () => {
    box.n += 1;
    await sleep(1);
    return box.n;
  };
}

export interface Shape {
  area(): number;
  grow(by: number): void;
}

export class Square implements Shape {
  constructor(private side: number) {}
  area(): number {
    return this.side * this.side;
  }
  grow(by: number) {
    this.side += by;
  }
}

export function total(shapes: Shape[]): number {
  let sum = 0;
  for (const s of shapes) {
    s.grow(1);
    sum += s.area();
  }
  return sum;
}
"#;

pub const APP: &str = r#"import { counter, named, Square, total } from "lib";

// Never called, which the load warns of: said once, also when the check loads the program again.
function main() {}

const count = counter();
await count();
console.log(named(), await count(), total([new Square(1), new Square(2)]));
"#;

/// A program `app` with the package `lib`, whose name constant is `name`.
pub fn write(dir: &Path, name: &str, helper: &str, app: &str) {
    let put = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    put("lib/package.velt", &manifest("name: \"lib\""));
    put("lib/src/lib.velt", LIB);
    put(
        "lib/src/helper.velt",
        &format!("export function helper(n: number): number {{\n  return {helper};\n}}\n"),
    );
    put(
        "app/package.velt",
        &manifest(&format!(
            "name: \"app\", define: {{ __NAME__: '\"{name}\"' }}, dependencies: {{ lib: {{ path: \"../lib\" }} }}"
        )),
    );
    put("app/main.velt", app);
}

/// How a program is run: whole, or by units with `VELT_UNITS_PACKAGES` and whether a unit that
/// isn't on disk is made.
#[derive(Clone, Copy)]
pub enum How {
    Whole,
    Units {
        packages: &'static str,
        make: bool,
    },
    /// The packages in a unit made over std's finished one, whatever is known of them (velt_sema `units::over`).
    Over,
}

pub const ALL: How = How::Units {
    packages: "all",
    make: true,
};

pub struct Ran {
    pub out: String,
    /// What it says besides the `velt-units:` lines.
    pub err: String,
    /// How many times a unit came from disk.
    pub loaded: usize,
    pub ok: bool,
    pub said: String,
}

/// `velt run` of the program, whole or with its packages in std's unit.
pub fn run(dir: &Path, how: How) -> Ran {
    run_as(dir, how, &["run", "main.velt"])
}

/// [`run`] with the command `args`.
pub fn run_as(dir: &Path, how: How, args: &[&str]) -> Ran {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "off")
        // Each run checks: an unchanged program would only be run again.
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove("VELT_UNITS_DECODE_TRACE")
        // A write to the finished unit fails the build instead of being counted.
        .env("VELT_UNITS_FREEZE", "panic");
    // (`VELT_UNITS_OVER=force` of the environment has all of these made so.)
    let units = match how {
        How::Whole => None,
        How::Units { packages, make } => Some((packages, make, "units")),
        How::Over => {
            cmd.env("VELT_UNITS_OVER", "force");
            Some(("all", true, "units-over"))
        }
    };
    if let Some((packages, make, units)) = units {
        cmd.env("VELT_UNITS", "2")
            .env("VELT_UNITS_PACKAGES", packages)
            .env("VELT_UNITS_DISK", dir.join(units));
        if make {
            cmd.env("VELT_UNITS_MAKE", "1");
        }
    }
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let err = said.lines().filter(|l| !l.starts_with("velt-units:"));
    Ran {
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: err.collect::<Vec<_>>().join("\n"),
        loaded: said.matches("std's unit loaded from disk").count(),
        ok: out.status.success(),
        said,
    }
}

/// Runs the program both ways: the same output and errors. Gives the run by units.
pub fn same(dir: &Path, how: How) -> Ran {
    same_as(&run(dir, How::Whole), dir, how)
}

/// Runs the program by units: the output and errors of `whole`, a run of it whole.
fn same_as(whole: &Ran, dir: &Path, how: How) -> Ran {
    let units = run(dir, how);
    assert_eq!(
        (&whole.out, &whole.err, whole.ok),
        (&units.out, &units.err, units.ok),
        "by units:\n{}",
        units.said
    );
    assert!(
        !units.said.contains("built whole-program"),
        "{}",
        units.said
    );
    units
}

/// The unit files there are, with when each was written.
pub fn units(dir: &Path) -> Vec<(String, std::time::SystemTime)> {
    let mut all: Vec<_> = (std::fs::read_dir(dir.join("units")).unwrap().flatten())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata()))
        .filter(|(name, _)| name.ends_with(".unit"))
        .map(|(name, m)| (name, m.unwrap().modified().unwrap()))
        .collect();
    all.sort();
    all
}

pub const CONVERTS: Option<&str> =
    Some("one of them converts a function to a type with other parameters");
pub const EXTENDS: Option<&str> = Some("it extends a package's class");

pub const IMPLEMENTS: Option<&str> = Some("it implements an interface a package calls through");

pub const PROXIES: Option<&str> = Some("it makes proxies");

/// Found first of a program whose proxies are seen as another type.
pub const VIEWS: Option<&str> = Some("it sees objects as other types");

/// A program that stores what throws in a function type of a package: no reason, as every function
/// type has the one error type. It does what it does whole all the same.
pub const STORES: Option<&str> = None;

/// Why the packages of a program run by units were checked with it, if they were.
pub fn left_out(ran: &Ran) -> Vec<&str> {
    (ran.said.lines())
        .filter_map(|l| l.split_once("are checked with the program: "))
        .map(|(_, why)| why)
        .collect()
}

/// Runs the programs of `folder` whole and by units: the same output, errors and exit, and the
/// packages left out of the unit for the reason expected alone.
pub fn check_programs(folder: &str, programs: &[(&str, Option<&str>)]) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/units_packages_programs")
        .join(folder);
    let files = (std::fs::read_dir(&from).unwrap())
        .filter(|e| e.as_ref().unwrap().path().is_file())
        .count();
    assert_eq!(files, programs.len() + 1, "a program without its reason");
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for (name, why) in programs {
        let program = from.join(format!("{name}.velt"));
        std::fs::copy(program, dir.join("app/main.velt")).unwrap();
        let whole = run(dir, How::Whole);
        for (from, how) in [
            ("made", ALL),
            ("loaded", ALL),
            ("made over std's", How::Over),
        ] {
            let ran = same_as(&whole, dir, how);
            assert!(!ran.out.is_empty() || !ran.ok, "{name}: {}", ran.said);
            assert_eq!(
                left_out(&ran),
                Vec::from_iter(*why),
                "{name}, {from}: {}",
                ran.said
            );
        }
    }
}

/// Runs the programs of `folder` whole and by units, whose package is refused in std's unit: it does
/// what it does whole.
pub fn refuse_programs(folder: &str, programs: &[&str]) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/units_packages_programs")
        .join(folder);
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    write(dir, "a", "n", "");
    std::fs::copy(from.join("lib.velt"), dir.join("lib/src/lib.velt")).unwrap();
    for name in programs {
        let program = from.join(format!("{name}.velt"));
        std::fs::copy(program, dir.join("app/main.velt")).unwrap();
        let ran = same(dir, ALL);
        let refused = "are checked with the program: one of them";
        assert!(ran.ok && ran.said.contains(refused), "{name}: {}", ran.said);
        assert!(
            units(dir).iter().all(|(u, _)| !u.contains('-')),
            "a unit is kept"
        );
    }
}
