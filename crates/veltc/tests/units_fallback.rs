//! A check by units that std's unit can't serve is a whole-program check (#2943 U5): with no unit
//! on disk for its std sources (the first check after an install or an edit of std), for a
//! program that shapes std's unit (`units::disk::shaped_by_program`), and for `get message()` on
//! an error class. It never checks all of std itself: std's unit is made by `velt cache warm`
//! (or by a check with `VELT_UNITS_MAKE=1`), and serves the checks after it.

mod no_window;
mod test_dir;

const HELLO: &str = "function main() {\n  console.log(\"hello\");\n}\n";

/// `velt check` of `src` by units with std's unit kept in `disk`, `VELT_UNITS_MAKE` as `make`
/// says: whether it passed, and its stderr.
fn check(dir: &std::path::Path, disk: &std::path::Path, src: &str, make: bool) -> (bool, String) {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    match make {
        true => cmd.env("VELT_UNITS_MAKE", "1"),
        false => cmd.env_remove("VELT_UNITS_MAKE"),
    };
    let out = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.success(), said)
}

/// The units std's unit is kept in under `disk`.
fn units_in(disk: &std::path::Path) -> usize {
    (std::fs::read_dir(disk).into_iter().flatten().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x == "unit"))
        .count()
}

/// With no unit on disk the check is whole-program and makes none; `velt cache warm` makes it,
/// and the next check is served from it.
#[test]
fn a_check_by_units_without_a_unit_is_whole_program_and_velt_cache_warm_makes_it() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (ok, said) = check(dir.path(), &disk, HELLO, false);
    assert!(ok, "{said}");
    assert!(said.contains("checked whole-program"), "{said}");
    assert_eq!(
        units_in(&disk),
        0,
        "a check without VELT_UNITS_MAKE made std's unit:\n{said}"
    );
    // An error is the whole-program check's.
    let (ok, said) = check(dir.path(), &disk, "const n: number = \"s\";\n", false);
    assert!(!ok, "{said}");
    assert!(said.contains("error"), "{said}");
    let warm = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["cache", "warm"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", &disk)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_MAKE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&warm.stderr);
    assert!(said.contains("std's unit is on disk"), "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
    let (ok, said) = check(dir.path(), &disk, HELLO, false);
    assert!(ok, "{said}");
    assert!(said.contains("std's unit loaded from disk"), "{said}");
    assert!(!said.contains("checked whole-program"), "{said}");
}

/// A program that shapes std's unit (adds to one of its interfaces) is checked whole-program, not with all
/// of std, unless the check makes std's unit (`VELT_UNITS_MAKE`), which checks it with all of std
/// as before.
#[test]
fn a_program_that_shapes_std_s_unit_is_checked_whole_program() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let src = "import type { Cookie } from \"velt/net/http\";\n\
               declare module \"velt/net/http\" {\n  interface Cookie { mine?: number; }\n}\n\
               function main() {\n  const c = { name: \"a\", value: \"b\", mine: 1 } as Cookie;\n  \
               console.log(c.mine);\n}\n";
    let (ok, said) = check(dir.path(), &disk, src, false);
    assert!(ok, "{said}");
    assert!(said.contains("checked whole-program"), "{said}");
    assert!(!said.contains("std's unit can't serve"), "{said}");
    // With a unit on disk the load has stubs, which the program can't use.
    let (ok, said) = check(dir.path(), &disk, HELLO, true);
    assert!(ok, "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
    let (ok, said) = check(dir.path(), &disk, src, false);
    assert!(ok, "{said}");
    assert!(said.contains("std's unit can't serve this check"), "{said}");
    assert_eq!(units_in(&disk), 1, "{said}");
}

/// A build by units of a program with `get message()` is a whole-program build too, also when its
/// check builds a source generator's host (`JSON.stringify` of a class), a whole-program check
/// of its own in the middle of the program's: the host's check left the program's refusal for it.
#[test]
fn a_build_by_units_with_get_message_and_a_generated_writer_is_whole_program() {
    let dir = test_dir::TestDir::new();
    let src = "class E extends Error {\n  get message(): string {\n    return \"g\";\n  }\n}\n\nclass P {\n  x = 1;\n}\n\nfunction main() {\n  console.log(JSON.stringify(new P()), String(new E()));\n}\n";
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir.path())
        .env("VELT_UNITS", "2")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_DISK")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_MAKE")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "{\"x\":1} Error: g\n");
}

/// How many times `velt check -v` of HELLO by units with std's unit kept in `disk` loaded the
/// program (its `velt: parse` timings), and its stderr.
fn loads(dir: &std::path::Path, disk: &std::path::Path) -> (usize, String) {
    std::fs::write(dir.join("main.velt"), HELLO).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "-v", "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_UNITS_MAKE")
        .env_remove("VELT_STD_SUMMARY_EAGER")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{said}");
    let n = said
        .lines()
        .filter(|l| l.starts_with("velt: parse"))
        .count();
    (n, said)
}

/// A cold check by units (no unit on disk at all) loads the program once, as the whole-program
/// check it is, not first with stubs of std, which loads std eagerly and is thrown away. With
/// some other std's unit on disk only the key of std's sources tells, which the load finds.
#[test]
fn a_cold_check_by_units_loads_the_program_once() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let (n, said) = loads(dir.path(), &disk);
    assert!(said.contains("checked whole-program"), "{said}");
    assert_eq!(n, 1, "{said}");
    // std's unit made, then its files replaced by facts of the same format for another key of
    // std's sources: the load with stubs runs, finds no unit for its key, and the check is
    // whole-program still.
    let (ok, said) = check(dir.path(), &disk, HELLO, true);
    assert!(ok, "{said}");
    let made: Vec<_> = std::fs::read_dir(&disk).unwrap().flatten().collect();
    for e in made {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(rest) = name.strip_suffix(".facts") {
            let (_, format) = rest.split_once('-').unwrap();
            std::fs::write(disk.join(format!("{:016x}-{format}.facts", 1u64)), "").unwrap();
        }
        std::fs::remove_file(e.path()).unwrap();
    }
    let (n, said) = loads(dir.path(), &disk);
    assert!(said.contains("checked whole-program"), "{said}");
    assert_eq!(n, 2, "{said}");
}

/// The whole-program check of a check by units that no unit on disk serves loads the program
/// again, which reports again what the first load did: a warning of the parse (`main` never
/// called in a file with top-level statements) is reported once, not once per load.
#[test]
fn a_check_no_unit_serves_reports_its_load_s_warnings_once() {
    let dir = test_dir::TestDir::new();
    let disk = dir.path().join("units");
    let src = "console.log(\"a\");\nfunction main() {}\n";
    let (passed, said) = check(dir.path(), &disk, src, false);
    assert!(passed, "{said}");
    assert!(said.contains("checked whole-program"), "{said}");
    assert_eq!(said.matches("is never called").count(), 1, "{said}");
}
