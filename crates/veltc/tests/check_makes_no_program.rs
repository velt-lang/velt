//! `velt check` makes no program for lowering (velt_sema `program::gives_none`): nothing reads one but
//! the check of what the program declares of the outside, which has it made as before.

mod no_window;
mod test_dir;

use std::path::Path;

/// `velt check` of `main.velt` in `dir`: did it pass, and what it said.
fn check(dir: &Path, by_unit: bool) -> (bool, String) {
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .env("VELT_UNITS", if by_unit { "2" } else { "off" })
        .env_remove("VELT_STD_SUMMARY")
        .env_remove("VELT_STD_KEEPS");
    if by_unit {
        velt.env("VELT_UNITS_DISK", dir.join("units"))
            .env("VELT_UNITS_MAKE", "1");
    }
    let out = velt.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

/// The checks of `said` that made no program, by the totals.
fn none_made(said: &str) -> bool {
    let totals = said.split("velt-sema: totals").last().unwrap_or_default();
    totals.contains("mark: no program made")
}

#[test]
fn a_check_makes_no_program() {
    for (what, src) in [
        ("hello", "console.log(1);\n"),
        (
            "a file read, with a class and an interface",
            "import { readFile } from \"velt/fs\";\n\
             interface Named {\n  name(): string;\n}\n\
             class A implements Named {\n  name(): string {\n    return \"a\";\n  }\n}\n\
             const all: Named[] = [new A()];\n\
             console.log(await readFile(all[0].name()));\n",
        ),
    ] {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let (ok, said) = check(dir.path(), false);
        assert!(ok && none_made(&said), "{what}, whole: {said}");
        // The first makes the unit.
        assert!(check(dir.path(), true).0, "{what}");
        let (ok, said) = check(dir.path(), true);
        assert!(ok && none_made(&said), "{what}, by the unit: {said}");
    }
}

/// What only making the program finds: two types that tuples with an array rest make one of (#4885).
/// Such a check makes it, and the error is there.
#[test]
fn what_making_the_program_reports_is_reported() {
    let dir = test_dir::TestDir::new();
    let src = "type Row = readonly [string, ...number[]];\n\
               type Back = readonly [number, ...string[]];\n\
               function head<R extends readonly unknown[]>(r: R): R[0] {\n  return r[0];\n}\n\
               const a: Row = [\"a\", 1];\nconst b: Back = [5, \"q\"];\n\
               const s: string = head(a);\nconst n: number = head(b);\nconsole.log(s, n);\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    for by_unit in [false, true, true] {
        let (ok, said) = check(dir.path(), by_unit);
        assert!(!ok && !none_made(&said), "{said}");
        assert!(
            said.contains("which is not supported yet in one program"),
            "{said}"
        );
    }
}

/// A `declare function` of the program's own is an error that the check of the declarations reports,
/// which reads them from the program.
#[test]
fn what_a_program_declares_of_the_outside_is_still_checked() {
    let dir = test_dir::TestDir::new();
    let src = "declare function outside(n: i32): i32;\nconsole.log(outside(1 as i32));\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let (ok, whole) = check(dir.path(), false);
    assert!(!ok && !none_made(&whole), "{whole}");
    assert!(whole.contains("declare function"), "{whole}");
    assert!(!check(dir.path(), true).0);
    let (ok, by_unit) = check(dir.path(), true);
    let errors = |said: &str| {
        let of_velt = |l: &&str| !l.starts_with("velt-");
        said.lines().filter(of_velt).collect::<Vec<_>>().join("\n")
    };
    assert!(!ok && !none_made(&by_unit), "{by_unit}");
    assert_eq!(errors(&by_unit), errors(&whole));
}
