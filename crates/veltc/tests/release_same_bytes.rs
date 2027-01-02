//! A `--release` build of an installed toolchain makes the same program to the byte whatever was built
//! and checked before, with the build cache warmed, empty or off, and in any folder and home: it starts
//! from the unit of std the toolchain carries, or from none, by the program alone.

use std::path::{Path, PathBuf};

mod installed;
mod no_window;
mod test_dir;

use installed::*;

/// Programs that start from the unit, and one that is built whole.
const PROGRAMS: &[(&str, bool)] = &[
    (
        "import { readFile } from \"velt/fs\";\n\nasync function main() {\n  console.log((await readFile(\"main.velt\")).length > 0);\n}\n",
        true,
    ),
    (
        "class P {\n  constructor(public n: number, public s: string) {}\n}\n\nfunction main() {\n  const p = JSON.parse('{\"n\":1,\"s\":\"a\"}') as P;\n  console.log(JSON.stringify(p), \"2024 a\".match(/\\d+/g));\n}\n",
        true,
    ),
    ("console.log([1, 2, 3].map((x) => x * 2).join(\" \"));\n", false),
];

const LOADED: &str = "std's unit loaded from disk";

struct Toolchain {
    prefix: PathBuf,
    out: PathBuf,
}

impl Toolchain {
    fn new(root: &Path) -> Option<Toolchain> {
        let prefix = install(root)?;
        let dir = prefix.join("lib").join("std-unit");
        let args = ["cache", "std-unit", "--out", &*dir.to_string_lossy()];
        let off = [("VELT_BUILD_CACHE", "off")];
        let o = velt_with(&prefix, root, &root.join("home"), &args, &off);
        assert!(o.status.success(), "{o:?}");
        let out = root.join("made");
        Some(Toolchain { prefix, out })
    }

    fn velt(&self, args: &[&str], dir: &Path, home: &Path, cache: &str) -> String {
        let env = [
            ("VELT_BUILD_CACHE", cache),
            ("VELT_UNITS_SAY", "1"),
            ("VELT_CACHE_WARM", "off"),
        ];
        let o = velt_with(&self.prefix, dir, home, args, &env);
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{args:?}: {said}");
        said
    }

    /// The release build of `dir`'s program, and what was said. What was compiled: the executable, but
    /// on Windows, where the linker writes the time into it, what clang is given.
    fn release(&self, dir: &Path, home: &Path, cache: &str) -> (Vec<u8>, String) {
        let out = self.out.to_string_lossy();
        if !cfg!(windows) {
            let args = ["build", "--release", "main.velt", "-o", &out];
            let said = self.velt(&args, dir, home, cache);
            return (std::fs::read(&self.out).unwrap(), said);
        }
        let env = [("VELT_BUILD_CACHE", cache), ("VELT_UNITS_SAY", "1")];
        let args = ["build", "--release", "--emit=llvm", "main.velt"];
        let o = velt_with(&self.prefix, dir, home, &args, &env);
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success() && !o.stdout.is_empty(), "{said}");
        (o.stdout, said)
    }
}

/// Every file of the notes that builds and checks leave, written over with `text`.
fn plant(cache: &Path, text: &str) -> usize {
    let notes = velt_build_cache::Cache::new(cache, u64::MAX).own_dir("rounds");
    let files = std::fs::read_dir(notes).into_iter().flatten().flatten();
    files
        .map(|e| std::fs::write(e.path(), text).unwrap())
        .count()
}

#[test]
fn a_release_build_is_the_same_whatever_was_built_before() {
    let tmp = test_dir::TestDir::new();
    let Some(velt) = Toolchain::new(tmp.path()) else {
        return;
    };
    let mut planted = 0;
    for (k, (src, by_unit)) in PROGRAMS.iter().enumerate() {
        let at = |path: &str| {
            let dir = tmp.path().join(path).join(format!("p{k}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("main.velt"), src).unwrap();
            dir
        };
        let (dir, moved) = (at("work"), at("another/folder"));
        let (home, other) = (tmp.path().join("home"), tmp.path().join("home2"));
        let cache = tmp.path().join(format!("cache{k}"));
        let cached = &*cache.to_string_lossy();
        let (first, said) = velt.release(&dir, &home, cached);
        assert_eq!(said.contains(LOADED), *by_unit, "{src}: {said}");
        assert!(!said.contains("prepared standard library"), "{said}");
        let same = |what: &str, dir: &Path, home: &Path, cache: &str| {
            let (bytes, said) = velt.release(dir, home, cache);
            assert!(bytes == first, "{what}: another program from {src}\n{said}");
        };
        same("built again", &dir, &home, cached);
        same("no build cache", &dir, &home, "off");
        let fresh = tmp.path().join(format!("fresh{k}"));
        same("moved", &moved, &other, &fresh.to_string_lossy());
        for args in [
            &["check", "main.velt"][..],
            &["build", "main.velt", "-o", "debug"],
        ] {
            velt.velt(args, &dir, &home, cached);
        }
        same("after a check and a debug build", &dir, &home, cached);
        // What they would note of a program that goes the other way: many rounds by the unit, few
        // whole, and a load for the other.
        for note in ["9 1 1 whole 1 -", "1 9 1 unit 9 -"] {
            planted += plant(&cache, note);
            same("a wrong note", &dir, &home, cached);
        }
    }
    assert!(planted > 0, "no build or check left a note to write over");
}

/// A toolchain whose unit is gone or damaged builds the program whole, and says so once.
#[test]
fn a_release_build_says_that_the_toolchain_has_no_unit_to_read() {
    let tmp = test_dir::TestDir::new();
    let Some(velt) = Toolchain::new(tmp.path()) else {
        return;
    };
    let (dir, home) = (tmp.path().join("work"), tmp.path().join("home"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.velt"), PROGRAMS[0].0).unwrap();
    let says = || {
        let (_, said) = velt.release(&dir, &home, "off");
        let lines = said.lines().filter(|l| l.contains("std-unit"));
        let of_it = lines.filter(|l| l.starts_with("warning:")).count();
        (of_it, said)
    };
    assert_eq!(says().0, 0);
    let units = velt.prefix.join("lib").join("std-unit");
    let unit = (std::fs::read_dir(&units).unwrap().flatten())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "unit"))
        .unwrap();
    let whole = std::fs::read(&unit).unwrap();
    std::fs::write(&unit, &whole[..whole.len() / 2]).unwrap();
    let (n, said) = says();
    assert!(n == 1 && !said.contains(LOADED), "damaged: {said}");
    std::fs::remove_dir_all(&units).unwrap();
    let (n, said) = says();
    assert_eq!(n, 1, "gone: {said}");
}
