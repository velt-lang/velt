//! A `--release` build of an installed toolchain links std's functions from the file the toolchain
//! carries (`lib/std-functions`), and clang compiles the rest.

use std::path::{Path, PathBuf};

mod installed;
mod no_window;
mod test_dir;

use installed::*;

/// A program that reads a file: with the scheduler, and little of its own.
const SRC: &str = "import { readFile } from \"velt/fs\";\n\nasync function main() {\n  console.log((await readFile(\"main.velt\")).length > 0);\n}\n";

/// A toolchain in `root` whose functions are those that two programs like [`SRC`] have.
fn toolchain(root: &Path) -> Option<PathBuf> {
    let prefix = install(root)?;
    let share = root.join("share");
    let programs = share.join("warm").join("functions");
    std::fs::create_dir_all(&programs).unwrap();
    for name in ["a", "b"] {
        let src = SRC.replace("> 0", "> 1");
        std::fs::write(programs.join(format!("{name}.velt")), src).unwrap();
    }
    let dir = prefix.join("lib").join("std-functions");
    let args = ["cache", "std-functions", "--out", &*dir.to_string_lossy()];
    let env = [
        ("VELT_BUILD_CACHE", "off"),
        ("VELT_SHARE", &*share.to_string_lossy()),
    ];
    let o = velt_with(&prefix, root, &root.join("home"), &args, &env);
    assert!(o.status.success(), "{o:?}");
    Some(prefix)
}

/// What is said of the functions linked: how many statements of theirs, and how many clang compiled.
fn linked(said: &str) -> Option<(usize, usize)> {
    let line = said.lines().find(|l| l.contains(" linked, "))?;
    let number = |before: &str| {
        let text = line.split(before).next()?;
        text.rsplit(' ').next()?.parse().ok()
    };
    Some((number(" statements")?, number(" left")?))
}

/// A release build links std's functions from the toolchain and compiles the little that is left; the
/// program does what it does without them. A file that is gone or damaged: one warning, and all of it is
/// compiled.
#[test]
fn a_release_build_links_the_functions_the_toolchain_has() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = toolchain(tmp.path()) else {
        return;
    };
    let (dir, home) = (tmp.path().join("work"), tmp.path().join("home"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.velt"), SRC).unwrap();
    let out = (tmp.path().join("made")).with_extension(std::env::consts::EXE_EXTENSION);
    let build = || {
        let args = [
            "build",
            "--release",
            "main.velt",
            "-o",
            &*out.to_string_lossy(),
        ];
        let env = [("VELT_BUILD_CACHE", "off"), ("VELT_STD_FUNCTIONS_SAY", "1")];
        let o = velt_with(&prefix, &dir, &home, &args, &env);
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{said}");
        let ran = no_window::command(&out).current_dir(&dir).output().unwrap();
        assert!(ran.status.success() && ran.stdout == b"true\n", "{ran:?}");
        let warnings = (said.lines())
            .filter(|l| l.starts_with("warning:") && l.contains("std-functions"))
            .count();
        (linked(&said), warnings, said, std::fs::read(&out).unwrap())
    };
    let (found, warnings, said, first) = build();
    let (there, left) = found.unwrap_or_else(|| panic!("nothing linked: {said}"));
    assert!(there > 10 * left, "{there} linked, {left} compiled: {said}");
    assert_eq!(warnings, 0, "{said}");
    // (On Windows the linker writes the time into it.)
    let (_, _, _, again) = build();
    assert!(cfg!(windows) || again == first, "other bytes");
    let functions = prefix.join("lib").join("std-functions");
    let file = (std::fs::read_dir(&functions).unwrap().flatten())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "bin"))
        .unwrap();
    let mut bytes = std::fs::read(&file).unwrap();
    bytes[60] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    let (found, warnings, said, _) = build();
    assert!(found.is_none() && warnings == 1, "damaged: {said}");
    std::fs::remove_dir_all(&functions).unwrap();
    let (found, warnings, said, _) = build();
    assert!(found.is_none() && warnings == 1, "gone: {said}");
}
