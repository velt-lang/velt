//! A program that changes what its packages were checked with is checked over their unit once, and its
//! next checks go over std's unit alone from the start (veltc `driver/packages_left_out.rs`, #7066).

mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};

const LIB: &str = "export class Shape {\n  area(): number {\n    return 1;\n  }\n}\n\nexport function area(s: Shape): number {\n  return s.area();\n}\n";
const PLAIN: &str = "import { area, Shape } from \"lib\";\nconsole.log(area(new Shape()));\n";
const EXTENDS: &str = "import { area, Shape } from \"lib\";\nclass Square extends Shape {\n  override area(): number {\n    return 4;\n  }\n}\nconsole.log(area(new Square()));\n";
const WRONG: &str =
    "import { area, Shape } from \"lib\";\nconst n: string = area(new Shape());\nconsole.log(n);\n";

const TRIED: &str = "are checked with the program: ";
const NOTED: &str = "the packages are left out of the unit: ";

struct Said {
    out: String,
    err: String,
    ok: bool,
}

impl Said {
    /// How many checks were made: each loads a unit.
    fn checks(&self) -> usize {
        self.err.matches("std's unit loaded from disk").count()
    }
}

fn velt(dir: &Path, app: &str, vars: &[(&str, &str)]) -> Said {
    std::fs::write(dir.join("app/main.velt"), app).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_SAY", "1")
        .env_remove("VELT_UNITS_MAKE")
        .envs(vars.iter().copied())
        .output()
        .unwrap();
    Said {
        out: String::from_utf8_lossy(&out.stdout).into_owned(),
        err: String::from_utf8_lossy(&out.stderr).into_owned(),
        ok: out.status.success(),
    }
}

/// The notes there are.
fn notes(dir: &Path) -> Vec<PathBuf> {
    let (mut found, mut pending) = (vec![], vec![dir.join("cache")]);
    while let Some(d) = pending.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            match e.path() {
                p if p.is_dir() => pending.push(p),
                p if p.components().any(|c| c.as_os_str() == "packages-left-out") => found.push(p),
                _ => {}
            }
        }
    }
    found
}

#[test]
fn a_program_whose_packages_are_left_out_is_checked_twice_once() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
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
        "app/package.velt",
        &manifest("name: \"app\", dependencies: { lib: { path: \"../lib\" } }"),
    );
    // Std's unit, and the one with the package.
    for packages in ["0", "all"] {
        let make = [("VELT_UNITS", "2"), ("VELT_UNITS_MAKE", "1")];
        let vars = [&make[..], &[("VELT_UNITS_PACKAGES", packages)]].concat();
        let made = velt(dir, PLAIN, &vars);
        assert!(made.ok && made.out == "1\n", "{}", made.err);
    }
    let run = |app: &str| {
        let all = [("VELT_UNITS", "always"), ("VELT_UNITS_PACKAGES", "all")];
        velt(dir, app, &all)
    };
    let fits = run(PLAIN);
    assert_eq!(
        (fits.out.as_str(), fits.checks()),
        ("1\n", 1),
        "{}",
        fits.err
    );
    assert!(
        !fits.err.contains(TRIED) && notes(dir).is_empty(),
        "{}",
        fits.err
    );

    let first = run(EXTENDS);
    assert_eq!(
        (first.out.as_str(), first.checks()),
        ("4\n", 2),
        "{}",
        first.err
    );
    assert!(first.err.contains(TRIED), "{}", first.err);
    // An edit of the program too.
    for app in [EXTENDS.to_string(), EXTENDS.replace("return 4", "return 9")] {
        let next = run(&app);
        assert_eq!(next.checks(), 1, "{}", next.err);
        assert!(
            next.err.contains(NOTED) && !next.err.contains(TRIED),
            "{}",
            next.err
        );
        assert!(next.ok && next.out.len() == 2, "{}", next.out);
    }

    // After its last check by the note the unit is tried again: with the reason still there the note
    // begins anew, and without it goes.
    let [note] = &notes(dir)[..] else {
        panic!("{:?}", notes(dir));
    };
    assert_eq!(std::fs::read_to_string(note).unwrap(), "2\n");
    std::fs::write(note, "20\n").unwrap();
    let tried = run(EXTENDS);
    assert_eq!(
        (tried.out.as_str(), tried.checks()),
        ("4\n", 2),
        "{}",
        tried.err
    );
    assert_eq!(std::fs::read_to_string(note).unwrap(), "0\n");
    std::fs::write(note, "20\n").unwrap();
    let served = run(PLAIN);
    assert_eq!(
        (served.out.as_str(), served.checks()),
        ("1\n", 1),
        "{}",
        served.err
    );
    assert!(!served.err.contains(NOTED), "{}", served.err);
    assert!(notes(dir).is_empty());

    // Errors are of one text of the program: no note, and they are the first check's to tell.
    let wrong = run(WRONG);
    assert!(!wrong.ok && wrong.checks() == 1, "{}", wrong.err);
    assert!(notes(dir).is_empty());
    // One that can't be read is none.
    run(EXTENDS);
    std::fs::write(&notes(dir)[0], "x").unwrap();
    let damaged = run(EXTENDS);
    assert_eq!(
        (damaged.out.as_str(), damaged.checks()),
        ("4\n", 2),
        "{}",
        damaged.err
    );
}
