//! `VELT_UNITS=auto` (velt_sema `units::at`, #2943): `velt check` starts from std's checked unit
//! when one on disk is of its std, target and compiler and the program is one that costs less so
//! (`driver::units_pay::pays`), and is the whole-program check otherwise.
//! Either way it says the same, and nothing about units.

mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};

/// A std of the test's own: a copy of the checkout's.
fn copy_std(to: &Path) -> PathBuf {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let (from, to) = (e.path(), to.join(e.file_name()));
            match from.is_dir() {
                true => copy(&from, &to),
                false => drop(std::fs::copy(&from, &to).unwrap()),
            }
        }
    }
    let std = to.join("std");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    std
}

struct Setup<'a> {
    velt: &'a Path,
    std: &'a Path,
    disk: &'a Path,
}

impl Setup<'_> {
    fn command(&self, args: &[&str], dir: &Path) -> std::process::Command {
        let mut cmd = no_window::command(self.velt);
        cmd.args(args)
            .current_dir(dir)
            .env("VELT_STD", self.std)
            .env("VELT_UNITS_DISK", self.disk)
            .env("VELT_BUILD_CACHE", "off");
        for v in [
            "VELT_UNITS",
            "VELT_UNITS_MAKE",
            "VELT_UNITS_SAY",
            "VELT_UNITS_FREEZE",
            "VELT_STD_SUMMARY_EAGER",
        ] {
            cmd.env_remove(v);
        }
        cmd
    }

    /// `velt check` of `src` with `args` more: whether std's unit served it, after comparing what
    /// it says with the whole-program check, whose answer is given too.
    fn check(&self, src: &str, args: &[&str]) -> (bool, bool, String) {
        let dir = test_dir::TestDir::new();
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        self.check_in(dir.path(), "main.velt", args)
    }

    /// [`Setup::check`] of program `file` in directory `dir`.
    fn check_in(&self, dir: &Path, file: &str, args: &[&str]) -> (bool, bool, String) {
        let args = [&["check", file], args].concat();
        let run = |env: &[(&str, &str)]| {
            let mut cmd = self.command(&args, dir);
            let out = cmd.envs(env.iter().copied()).output().unwrap();
            let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
            (out.status.code(), text(&out.stdout), text(&out.stderr))
        };
        let whole = run(&[("VELT_UNITS", "off")]);
        let auto = run(&[("VELT_UNITS", "auto")]);
        assert_eq!(whole, auto, "{file}");
        let (_, _, said) = run(&[("VELT_UNITS", "auto"), ("VELT_UNITS_SAY", "1")]);
        let served = said.contains("std's unit loaded from disk") && !said.contains("can't serve");
        (served, whole.0 == Some(0), whole.2)
    }
}

/// Files of `disk` with extension `kind`.
fn files(disk: &Path, kind: &str) -> Vec<PathBuf> {
    (std::fs::read_dir(disk).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == kind))
        .collect()
}

const HELLO: &str = "import type { Cookie } from \"velt/net/http\";\nawait sleep(0);\nconsole.log(\"hi\", new Map([[1, 2]]).size);\n";

/// Programs that load little of std and name nothing that uses more of it (the second only says so).
const SMALL: [&str; 2] = [
    "console.log(\"hi\", [1, 2].length);\n",
    "// Nothing here is async.\nconsole.log([1, 2].map((x) => x + 1));\n",
];

/// Ones that do: a map, `async` code.
const NAMING: [&str; 2] = [
    "console.log(\"hi\", new Map([[1, 2]]).size);\n",
    "await sleep(0);\nconsole.log(1);\n",
];

/// A program without `async` code that loads much of std.
const MUCH_OF_STD: &str = "import type { Cookie } from \"velt/net/http\";\n\
                           const c = { name: \"a\", value: \"b\" } as Cookie;\n\
                           console.log(c.name);\n";

/// A program that loads much of std, awaits a value, and has something for the lint to say.
const LINTED: &str = "import type { Cookie } from \"velt/net/http\";\n\
                      class Node {\n  parent: Node | null = null;\n  kids: Node[] = [];\n}\n\
                      function leaf(): Node {\n  const root = new Node();\n  const kid = new Node();\n  \
                      kid.parent = root;\n  root.kids.push(kid);\n  return kid;\n}\n\
                      function sum(xs: number[]): number {\n  let total = 0;\n  \
                      xs.forEach((x) => { total += x; });\n  return total;\n}\n\
                      async function main() {\n  await null;\n  \
                      const c = { name: \"a\", value: \"b\" } as Cookie;\n  \
                      console.log(c.name, leaf().parent === null, sum([1, 2]));\n}\n";

/// Errors of every stage of the check, in two functions, one in a call of std.
const WRONG: &str = r#"import type { Cookie } from "velt/net/http";
import { parse } from "velt/encoding/json";
function a(): number {
  const x: number = "text";
  return missing + x;
}
function b(xs: string[]): string {
  const m = new Map<string, number>();
  m.set(1, "one");
  xs.push(3);
  return parse<number>(4);
}
await sleep(0);
console.log(a(), b([]));
"#;

#[test]
fn a_unit_of_the_same_std_target_and_compiler_serves_a_check_and_no_other_does() {
    let tmp = test_dir::TestDir::new();
    let std = copy_std(tmp.path());
    let disk = tmp.path().join("units");
    let velt = Path::new(env!("CARGO_BIN_EXE_velt"));
    let on = Setup {
        velt,
        std: &std,
        disk: &disk,
    };

    // None on disk: a whole-program check, which makes none.
    let (served, ok, said) = on.check(HELLO, &[]);
    assert!(!served && ok, "{said}");
    assert_eq!(files(&disk, "unit").len(), 0);

    let made = on
        .command(&["cache", "warm"], tmp.path())
        .env("VELT_UNITS", "auto")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&made.stderr).into_owned();
    assert!(made.status.success(), "{said}");
    let (unit, facts) = (files(&disk, "unit"), files(&disk, "facts"));
    assert_eq!((unit.len(), facts.len()), (1, 1), "{said}");
    let (unit, facts) = (&unit[0], &facts[0]);

    let (served, ok, said) = on.check(HELLO, &[]);
    assert!(served && ok, "{said}");
    let (served, ok, said) = on.check(WRONG, &[]);
    assert!(served && !ok, "{said}");
    assert!(said.matches("error").count() >= 5, "{said}");

    // The summaries of the `with` checks are also asked for the functions std gives as values
    // (`fnAddress(neverPolled)`, in the code for http servers), which the program doesn't name.
    let goldens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let http = goldens.join("lang/errors/http_server");
    let (served, _, said) = on.check_in(&http, "std_handle_forge.velt", &[]);
    assert!(served, "{said}");

    // A check of a program that loads little of std costs more from the unit, however it is
    // written; one that loads much of std costs less.
    for small in SMALL.iter().chain(&NAMING) {
        let (served, ok, said) = on.check(small, &[]);
        assert!(!served && ok, "{small}: {said}");
    }
    let (served, ok, said) = on.check(MUCH_OF_STD, &[]);
    assert!(served && ok, "{said}");

    // So does a build, and the first one of a program that names what uses much of the little it loads.
    let dir = test_dir::TestDir::new();
    let built = |src: &str| {
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let vir = on
            .command(&["build", "main.velt", "--emit", "vir"], dir.path())
            .envs([("VELT_UNITS", "auto"), ("VELT_UNITS_SAY", "1")])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&vir.stderr).into_owned();
        assert!(vir.status.success(), "{src}: {said}");
        (said.contains("std's unit loaded"), said)
    };
    let (by_unit, said) = built(MUCH_OF_STD);
    assert!(by_unit, "{said}");
    for small in SMALL {
        let (by_unit, said) = built(small);
        assert!(!by_unit, "{small}: {said}");
    }
    for naming in NAMING {
        let (by_unit, said) = built(naming);
        assert!(by_unit, "{naming}: {said}");
    }

    // One whose modules the lint reads after it is whole: std's are stubs in the unit's. It has the
    // findings of a whole one, asked for by a flag and by the package, and a plain one is served.
    let dir = test_dir::TestDir::new();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    let main = dir.path().join("src/main.velt");
    let said = |args: &[&str], units: &str| {
        // (`--fix` writes it.)
        std::fs::write(&main, LINTED).unwrap();
        // (With a home, so with the answers and the notes that checks keep.)
        let home = dir.path().join("home");
        let cache = home.join("build-cache");
        let env = [("VELT_UNITS", units), ("VELT_UNITS_SAY", "1")];
        let env = env.map(|(k, v)| (k, std::ffi::OsString::from(v)));
        let kept = [("VELT_HOME", home), ("VELT_BUILD_CACHE", cache)];
        let env = env.into_iter().chain(kept.map(|(k, v)| (k, v.into())));
        let out = on.command(args, dir.path()).envs(env).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        // (The first check: after it `--perf` builds the program, which may go by units.)
        let check = err.split("the check took").next().unwrap();
        let served = check.contains("std's unit loaded");
        let err: Vec<&str> = (err.lines().filter(|l| !l.starts_with("velt-units: "))).collect();
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        let fixed = std::fs::read_to_string(&main).unwrap();
        (served, format!("{out}{}\n{fixed}", err.join("\n")))
    };
    let file = "src/main.velt";
    assert!(said(&["check", file], "auto").0);
    let perf = ["check", "--perf", file];
    let fix = ["check", "--perf", "--fix=review", file];
    let lint = "import type { Package } from \"velt/package\";\n\
                export const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  \
                lint: { perf: \"warn\" },\n};\n";
    let cases = [
        (&perf[..], "perf(foreach-capture)"),
        (&fix, "perf(cycle-capable)"),
        (&["check"], "perf(foreach-capture)"),
    ];
    for (args, finding) in cases {
        if args.len() == 1 {
            std::fs::write(dir.path().join("package.velt"), lint).unwrap();
        }
        let whole = said(args, "off").1;
        assert!(whole.contains(finding), "{args:?}: {whole}");
        for units in ["auto", "auto", "always"] {
            let (served, found) = said(args, units);
            assert!(!served, "{args:?}: {found}");
            assert_eq!(found, whole, "{args:?}, {units}");
        }
    }

    // Another target's std has other modules.
    let other = match cfg!(windows) {
        true => "x86_64-unknown-linux-gnu",
        false => "x86_64-pc-windows-msvc",
    };
    let (served, ok, said) = on.check(HELLO, &["--target", other]);
    assert!(!served && ok, "{said}");

    // A damaged file: a byte changed, half of it, nothing.
    for file in [unit, facts] {
        let whole = std::fs::read(file).unwrap();
        let mut changed = whole.clone();
        let at = changed.len() * 2 / 3;
        changed[at] ^= 0x20;
        for bytes in [&changed[..], &whole[..whole.len() / 2], &[]] {
            std::fs::write(file, bytes).unwrap();
            let (served, ok, said) = on.check(HELLO, &[]);
            assert!(!served && ok, "{file:?}, {} bytes: {said}", bytes.len());
        }
        std::fs::write(file, &whole).unwrap();
    }
    assert!(on.check(HELLO, &[]).0, "whole again");

    // An edited std: what the edit adds is there, and the unit serves again once it is undone.
    let edited = std.join("path/index.velt");
    let edited = match edited.is_file() {
        true => edited,
        false => std.join("path.velt"),
    };
    let text = std::fs::read_to_string(&edited).unwrap();
    let more = format!("{text}\nexport function added(): number {{\n  return 1;\n}}\n");
    std::fs::write(&edited, more).unwrap();
    let uses = "import { added } from \"velt/path\";\nimport type { Cookie } from \"velt/net/http\";\nawait sleep(0);\nconsole.log(added());\n";
    let (served, ok, said) = on.check(uses, &[]);
    assert!(!served && ok, "{said}");
    std::fs::write(&edited, text).unwrap();
    assert!(on.check(HELLO, &[]).0, "the edit undone");
    let (served, ok, said) = on.check(uses, &[]);
    assert!(served && !ok, "{said}");
}

/// A unit a check made is of the executable that made it: a rebuilt compiler of the same version
/// makes its own.
#[test]
fn a_unit_made_by_another_build_of_the_compiler_serves_none() {
    let tmp = test_dir::TestDir::new();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let disk = tmp.path().join("units");
    let velt = Path::new(env!("CARGO_BIN_EXE_velt"));
    let on = Setup {
        velt,
        std: &std,
        disk: &disk,
    };
    std::fs::write(tmp.path().join("main.velt"), HELLO).unwrap();
    let made = on
        .command(&["check", "main.velt"], tmp.path())
        .envs([("VELT_UNITS", "2"), ("VELT_UNITS_MAKE", "1")])
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(on.check(HELLO, &[]).0, "the same compiler");
    let other = tmp.path().join(velt.file_name().unwrap());
    std::fs::copy(velt, &other).unwrap();
    let file = std::fs::File::options().write(true).open(&other).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
        .unwrap();
    drop(file);
    let on = Setup {
        velt: &other,
        std: &std,
        disk: &disk,
    };
    let (served, ok, said) = on.check(HELLO, &[]);
    assert!(!served && ok, "{said}");
}

/// `velt cache warm` makes the unit in the build cache, where a check finds it: two at once are
/// one whole unit, what one that was stopped left behind is never read, and a cache that can't be
/// written to makes a check whole-program.
#[test]
fn the_warm_up_makes_the_unit_in_the_build_cache() {
    let tmp = test_dir::TestDir::new();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    std::fs::write(tmp.path().join("main.velt"), SMALL[0]).unwrap();
    std::fs::create_dir(tmp.path().join("share")).unwrap();
    // Without warm-up programs: the unit is made first, and only the rest fails.
    let velt = |args: &[&str], cache: &Path| {
        let mut cmd = no_window::command(Path::new(env!("CARGO_BIN_EXE_velt")));
        cmd.args(args)
            .current_dir(tmp.path())
            .env("VELT_STD", &std)
            .env("VELT_SHARE", tmp.path().join("share"))
            .env("VELT_BUILD_CACHE", cache)
            // A small program goes by the unit only so.
            .env("VELT_UNITS", "always")
            .env("VELT_UNITS_SAY", "1")
            .env_remove("VELT_UNITS_DISK")
            .env_remove("VELT_UNITS_MAKE")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        cmd
    };
    let check = |cache: &Path| {
        let out = velt(&["check", "main.velt"], cache).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{said}");
        said.contains("std's unit loaded from disk")
    };
    let cache = tmp.path().join("cache");
    assert!(!check(&cache), "none made yet");
    let makers = [0, 1].map(|_| velt(&["cache", "warm"], &cache).spawn().unwrap());
    for maker in makers {
        let out = maker.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("std's unit is on disk"), "{said}");
    }
    // Below the cache's layout version.
    let kept = (std::fs::read_dir(&cache).unwrap().flatten())
        .map(|e| e.path().join("std-unit/own"))
        .find(|d| d.is_dir())
        .expect("the cache's directory of units");
    let units = files(&kept, "unit");
    assert_eq!((units.len(), files(&kept, "tmp").len()), (1, 0));
    assert!(check(&cache));

    // What killed warm-ups left is removed by the next, but not what one is writing now.
    let left = [kept.join("a.1.tmp"), kept.join("warm-1")];
    std::fs::create_dir(&left[1]).unwrap();
    std::fs::write(&left[0], "").unwrap();
    let writing = kept.join("b.2.tmp");
    std::fs::write(&writing, "").unwrap();
    // (A directory's time is set through a handle only on Unix.)
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
    let file = std::fs::File::options().write(true).open(&left[0]).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    #[cfg(unix)]
    (std::fs::File::open(&left[1]).unwrap().set_modified(old)).unwrap();
    velt(&["cache", "warm"], &cache).output().unwrap();
    assert!(!left[0].exists() && writing.exists());
    assert_eq!(left[1].exists(), cfg!(not(unix)));
    std::fs::remove_file(&writing).unwrap();

    // Its name is taken by a directory, so it can't be written: the older unit beside it is not
    // this std's.
    let older = kept.join("older.unit");
    std::fs::rename(&units[0], &older).unwrap();
    std::fs::create_dir(&units[0]).unwrap();
    let out = velt(&["cache", "warm"], &cache).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains("is on disk"), "{said}");
    std::fs::remove_dir(&units[0]).unwrap();
    std::fs::rename(&older, &units[0]).unwrap();
    assert!(check(&cache));

    // Half a unit under the name it is written under, and no whole one.
    let whole = std::fs::read(&units[0]).unwrap();
    std::fs::write(units[0].with_extension("1.tmp"), &whole[..whole.len() / 2]).unwrap();
    std::fs::remove_file(&units[0]).unwrap();
    assert!(!check(&cache));

    // The cache's place is a file: nothing can be made there.
    let none = tmp.path().join("none");
    std::fs::write(&none, "").unwrap();
    let out = velt(&["cache", "warm"], &none).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        !said.contains("panicked") && !said.contains("is on disk"),
        "{said}"
    );
    assert!(!check(&none));
}
