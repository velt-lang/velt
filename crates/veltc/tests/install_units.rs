//! std's unit in an installed toolchain (`lib/std-unit`, velt_sema `units`), and the one with a
//! program's packages beside it, which goes into the build cache.

use std::path::{Path, PathBuf};

mod installed;
mod no_window;
mod test_dir;
mod unit_makers;

use installed::*;

/// Every file below `dir`, by its path there, with its contents.
fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut found = std::collections::BTreeMap::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for path in (std::fs::read_dir(d).unwrap().flatten()).map(|e| e.path()) {
            if path.is_dir() {
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    found
}

/// An installed toolchain, whose own unit is of std alone, has the one with a program's packages made
/// in the cache, once: its checks find it there, and programs without packages go on with the
/// toolchain's.
#[test]
fn an_installed_toolchain_makes_the_unit_with_packages_once() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let put = |path: &str, text: &str| {
        let path = work.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{rest} }};\n")
    };
    put("lib/package.velt", &manifest("lib", ""));
    put(
        "lib/src/lib.velt",
        "export function twice(n: number): number {\n  return n * 2;\n}\n",
    );
    let uses = ", dependencies: { lib: { path: \"../lib\" } }";
    put("app/package.velt", &manifest("app", uses));
    put(
        "app/main.velt",
        "import { twice } from \"lib\";\nconsole.log(twice(2));\n",
    );
    put("plain/main.velt", "console.log(1);\n");
    let home = tmp.path().join("home");
    let out = prefix.join("lib").join("std-unit");
    let args = ["cache", "std-unit", "--out", &*out.to_string_lossy()];
    let off = [("VELT_BUILD_CACHE", "off")];
    assert!(velt_with(&prefix, &work, &home, &args, &off)
        .status
        .success());
    let cache = home.join("cache");
    let units = velt_build_cache::Cache::new(&cache, u64::MAX).own_dir("std-unit");
    let check_once = |program: &str| {
        let env = [
            ("VELT_BUILD_CACHE", &*cache.to_string_lossy()),
            ("VELT_UNITS", "always"),
            ("VELT_UNITS_PACKAGES", "all"),
            ("VELT_UNITS_SAY", "1"),
            ("VELT_CACHE_WARM", "on"),
            // Makers with the priority of any process (tests/unit_makers).
            ("VELT_UNDER_LOAD", "1"),
            ("CI", ""),
        ];
        let o = velt_with(
            &prefix,
            &work.join(program),
            &home,
            &["check", "main.velt"],
            &env,
        );
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{err}");
        err
    };
    // The other tests' makers may have the memory for a while.
    let lacks_memory =
        |said: &str| said.contains("not made in the background") && said.contains("of memory");
    let check = |program: &str| {
        let start = std::time::Instant::now();
        loop {
            let said = check_once(program);
            let never = said.contains("the machine has");
            if !lacks_memory(&said) || never || start.elapsed().as_secs() > 240 {
                return said;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    };
    const STARTED: &str = "making the unit in the background";
    let first = check("app");
    if lacks_memory(&first) {
        eprintln!("skipped: {first}");
        return;
    }
    assert!(first.contains(STARTED), "{first}");
    assert!(first.contains("std's unit loaded from disk"), "{first}");
    let of = |x: &str| {
        let all = std::fs::read_dir(&units).into_iter().flatten().flatten();
        all.filter(|e| e.path().extension().is_some_and(|e| e == x))
            .count()
    };
    let start = std::time::Instant::now();
    while of("unit") == 0 || of("mark") > 0 {
        assert!(start.elapsed().as_secs() < 240, "no unit was made");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let next = check("app");
    assert!(!next.contains(STARTED), "{next}");
    assert!(
        !next.contains("no unit on disk with the program's packages"),
        "{next}"
    );
    let plain = check("plain");
    assert!(
        plain.contains("std's unit loaded from disk") && !plain.contains(STARTED),
        "{plain}"
    );
    assert_eq!((of("unit"), of("facts")), (1, 0));
    // A package that can't be in one: nothing is made in its place.
    put(
        "lib/src/lib.velt",
        "export function twice(n: number): number {\n  return n * 2;\n}\n\nexport class Box {\n  held = [];\n  size = 1;\n}\n",
    );
    assert!(check("app").contains(STARTED));
    let refused = || {
        let all = std::fs::read_dir(&units).into_iter().flatten().flatten();
        all.filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .any(|t| t.starts_with("never"))
    };
    while !refused() {
        assert!(
            start.elapsed().as_secs() < 240,
            "nothing says it was refused"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        (of("unit"), of("facts")),
        (1, 0),
        "a unit of std alone was made"
    );
    unit_makers::ended(&cache);
}

/// Two programs with a package of theirs, in two versions, and two without, in one home: each has its
/// own unit at once, whichever was made before. The first ones' code is generated for them, which
/// the check that makes their unit is offered from the check before: it finds it is not for it and
/// checks again, over the unit it has just made.
#[test]
fn a_unit_with_packages_leaves_the_toolchain_s_in_use() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let put = |path: &str, text: &str| {
        let path = work.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: {rest} }};\n")
    };
    for (lib, app, version) in [("lib1", "app1", 1), ("lib2", "app2", 2)] {
        put(
            &format!("{lib}/package.velt"),
            &manifest("lib", &format!("\"0.{version}.0\"")),
        );
        put(
            &format!("{lib}/src/lib.velt"),
            &format!("export function times(n: number): number {{\n  return n * {version};\n}}\n"),
        );
        let uses = format!("\"0.1.0\", dependencies: {{ lib: {{ path: \"../{lib}\" }} }}");
        put(&format!("{app}/package.velt"), &manifest(app, &uses));
        put(
            &format!("{app}/main.velt"),
            "import { times } from \"lib\";\n\nclass Order {\n  constructor(public n: number, public note: string) {}\n}\nconsole.log(JSON.stringify(new Order(times(2), \"n\")));\n",
        );
    }
    put("plain/main.velt", "console.log(1);\n");
    put(
        "files/main.velt",
        "import { existsSync } from \"velt/fs\";\nconsole.log(existsSync(\"x\"));\n",
    );
    let home = tmp.path().join("home");
    let out = prefix.join("lib").join("std-unit");
    let args = ["cache", "std-unit", "--out", &*out.to_string_lossy()];
    let off = [("VELT_BUILD_CACHE", "off")];
    assert!(velt_with(&prefix, &work, &home, &args, &off)
        .status
        .success());
    let cache = home.join("cache");
    let units = velt_build_cache::Cache::new(&cache, u64::MAX).own_dir("std-unit");
    let check = |program: &str| {
        let env = [
            ("VELT_BUILD_CACHE", &*cache.to_string_lossy()),
            ("VELT_UNITS", "always"),
            ("VELT_UNITS_PACKAGES", "all"),
            ("VELT_UNITS_SAY", "1"),
            ("VELT_CACHE_WARM", "on"),
            // Makers with the priority of any process (tests/unit_makers).
            ("VELT_UNDER_LOAD", "1"),
            ("CI", ""),
        ];
        let dir = work.join(program);
        let o = velt_with(&prefix, &dir, &home, &["check", "main.velt"], &env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{program}: {err}");
        err
    };
    let of = |x: &str| {
        let all = std::fs::read_dir(&units).into_iter().flatten().flatten();
        all.filter(|e| e.path().extension().is_some_and(|e| e == x))
            .count()
    };
    const STARTED: &str = "making the unit in the background";
    const WITHOUT: &str = "no unit on disk with the program's packages";
    let serves = |program: &str| {
        let said = check(program);
        assert!(
            said.contains("std's unit loaded from disk")
                && !said.contains(WITHOUT)
                && !said.contains(STARTED),
            "{program}: {said}"
        );
    };
    serves("plain");
    for (made, app) in ["app1", "app2"].into_iter().enumerate() {
        let first = check(app);
        if first.contains("not made in the background") && first.contains("of memory") {
            eprintln!("skipped: {first}");
            return;
        }
        // Over std's unit, the toolchain's.
        assert!(
            first.contains(STARTED)
                && first.contains(WITHOUT)
                && first.contains("std's unit loaded from disk"),
            "{app}: {first}"
        );
        let start = std::time::Instant::now();
        while of("unit") <= made || of("mark") > 0 {
            assert!(start.elapsed().as_secs() < 240, "no unit was made");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        serves("plain");
        serves("files");
        serves(app);
    }
    serves("app1");
    assert_eq!((of("unit"), of("facts")), (2, 0));
    unit_makers::ended(&cache);
}

/// A toolchain carries std checked as a unit of its own (`lib/std-unit`, written by
/// `velt cache std-unit`): the first check and build of an install, whatever its place and its files'
/// times, take it where they look for a unit, and write nothing there. One that isn't of this std or
/// this compiler, or is damaged, is not used, and the program is checked as without it.
#[test]
fn an_installed_toolchain_s_std_unit_serves_the_first_check() {
    let tmp = test_dir::TestDir::new();
    let Some(packaged) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let out = packaged.join("lib").join("std-unit");
    let args = ["cache", "std-unit", "--out", &*out.to_string_lossy()];
    // Twice: packaging again leaves one unit.
    for _ in 0..2 {
        let off = [("VELT_BUILD_CACHE", "off")];
        let made = velt_with(&packaged, &work, &tmp.path().join("home"), &args, &off);
        let said = String::from_utf8_lossy(&made.stderr).into_owned();
        assert!(made.status.success(), "{said}");
        let mut kinds: Vec<_> = (tree(&out).keys())
            .map(|p| p.extension().unwrap().to_string_lossy().into_owned())
            .collect();
        kinds.sort();
        assert_eq!(kinds, ["facts", "unit"], "{said}");
    }

    // The install: a copy at another place, its files written later than the packaged ones.
    let prefix = tmp.path().join("installed").join("velt");
    copy_tree(&packaged, &prefix);
    std::fs::remove_dir_all(&packaged).unwrap();
    let unit = prefix.join("lib").join("std-unit");
    let shipped = tree(&unit);
    let main = "async function f(): Promise<number> {\n  return 1;\n}\n\
                async function main() {\n  console.log(`hi ${1 + (await f())}`);\n}\n";
    std::fs::write(work.join("a.velt"), main).unwrap();
    let wrong = "class A implements Disposable {}\nconsole.log(new A());\n";
    std::fs::write(work.join("wrong.velt"), wrong).unwrap();
    let mut homes = 0;
    // On a machine where Velt never ran: its output, and whether std's unit was loaded.
    let mut fresh = |args: &[&str], units: &str| {
        homes += 1;
        let home = tmp.path().join(format!("home-{homes}"));
        let cache = home.join("cache");
        let env = [
            ("VELT_BUILD_CACHE", &*cache.to_string_lossy()),
            ("VELT_UNITS", units),
            ("VELT_UNITS_SAY", "1"),
        ];
        let o = velt_with(&prefix, &work, &home, args, &env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        let kept = (cache.is_dir().then(|| tree(&cache)).into_iter().flatten())
            .filter(|(p, _)| p.extension().is_some_and(|x| x == "unit"));
        assert_eq!(kept.count(), 0, "a unit in the cache: {err}");
        let loaded = err.contains("std's unit loaded from disk");
        (o, err, loaded)
    };
    let (o, err, loaded) = fresh(&["check", "a.velt"], "always");
    assert!(o.status.success() && loaded, "{err}");
    let (o, err, loaded) = fresh(&["run", "a.velt"], "always");
    assert!(loaded, "{err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hi 2\n", "{err}");
    let (o, err, loaded) = fresh(&["check", "a.velt"], "off");
    assert!(o.status.success() && !loaded, "{err}");
    // An error's note names std's file where it is installed, not where it was packaged.
    let (with, without) = (
        fresh(&["check", "wrong.velt"], "always"),
        fresh(&["check", "wrong.velt"], "off"),
    );
    let errors = |e: &str| -> Vec<String> {
        let said = |l: &&str| !l.starts_with("velt-units: ") && !l.starts_with("velt: prebuilt");
        let lines = e.lines().filter(said);
        lines.map(str::to_string).collect()
    };
    assert!(with.2 && !with.0.status.success(), "{}", with.1);
    assert_eq!(errors(&with.1), errors(&without.1));
    // (On Windows a path of std's has both separators.)
    let slashes = |s: &str| s.replace('\\', "/");
    let named = slashes(&prefix.join("std/lang/disposable").to_string_lossy());
    assert!(slashes(&with.1).contains(&named), "{named}: {}", with.1);
    assert_eq!(
        tree(&unit),
        shipped,
        "the toolchain's directory was written"
    );

    // Damaged in the middle, cut short, and with damaged facts: checked as without a unit.
    for (path, bytes) in &shipped {
        let mut flipped = bytes.clone();
        flipped[bytes.len() / 2] ^= 0x15;
        for damaged in [flipped, bytes[..bytes.len() / 2].to_vec(), vec![]] {
            std::fs::write(unit.join(path), damaged).unwrap();
            let (o, err, loaded) = fresh(&["check", "a.velt"], "always");
            assert!(o.status.success() && !loaded, "{}: {err}", path.display());
        }
        std::fs::write(unit.join(path), bytes).unwrap();
    }
    let (_, err, loaded) = fresh(&["check", "a.velt"], "always");
    assert!(loaded, "{err}");

    // Another compiler: the executable with another version in it.
    #[cfg(target_os = "linux")]
    {
        let exe = prefix.join("bin").join(EXE);
        let own = std::fs::read(&exe).unwrap();
        let version = env!("CARGO_PKG_VERSION").as_bytes();
        let mut other = own.clone();
        let mut at = 0;
        while let Some(i) = (other[at..].windows(version.len())).position(|w| w == version) {
            other[at + i] ^= 1;
            at += i + version.len();
        }
        assert!(at > 0, "no version in the executable");
        // Or one of the same version, built from other sources.
        let longer = [&own[..], b"0"].concat();
        for bytes in [other, longer] {
            std::fs::write(&exe, &bytes).unwrap();
            let (o, err, loaded) = fresh(&["check", "a.velt"], "always");
            assert!(o.status.success() && !loaded, "{err}");
        }
        std::fs::write(&exe, &own).unwrap();
    }

    // The installed snapshot and unit together, with no build cache from a previous use.
    // The unit's key has already read and hashed the files. A check need not load the
    // texts of the other quarter million lines of std for its stubs.
    let snapshot = prefix.join("lib/std-snapshot");
    let made = velt_with(
        &prefix,
        &work,
        &tmp.path().join("pack"),
        &[
            "cache",
            "std-snapshot",
            "--out",
            &snapshot.to_string_lossy(),
        ],
        &[("VELT_BUILD_CACHE", "off")],
    );
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let snap = snapshot.join("std.snapshot");
    let saved = std::fs::metadata(&snap).unwrap().permissions();
    let mut readonly = saved.clone();
    readonly.set_readonly(true);
    std::fs::set_permissions(&snap, readonly).unwrap();
    let (o, err, loaded) = fresh(&["check", "a.velt", "-v"], "always");
    std::fs::set_permissions(&snap, saved).unwrap();
    assert!(o.status.success() && loaded, "{err}");
    let lines = err.lines().find_map(|line| {
        line.strip_prefix("velt: ")?
            .strip_suffix(" std lines loaded")?
            .parse::<usize>()
            .ok()
    });
    assert!(lines.is_some_and(|n| n < 100_000), "{err}");

    // A std of the user's own, even beside the same snapshot. A same-size edit
    // to an unused source must still disqualify the installed unit.
    let other = prefix.join("other-std");
    copy_tree(&prefix.join("std"), &other);
    let path = other.join("compress/index.velt");
    let mut bytes = std::fs::read(&path).unwrap();
    let space = bytes.iter_mut().find(|c| **c == b' ').unwrap();
    *space = b'\t';
    std::fs::write(path, bytes).unwrap();
    let o = velt_with(
        &prefix,
        &work,
        &tmp.path().join("other-home"),
        &["check", "a.velt"],
        &[
            ("VELT_STD", &other.to_string_lossy()),
            ("VELT_UNITS", "always"),
            ("VELT_UNITS_SAY", "1"),
        ],
    );
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        o.status.success() && !err.contains("std's unit loaded from disk"),
        "{err}"
    );

    // One byte of std changed, in a comment of a file the program doesn't use.
    let edited = prefix.join("std/compress/index.velt");
    let mut text = std::fs::read_to_string(&edited).unwrap();
    text.push('\n');
    std::fs::write(&edited, text).unwrap();
    let (o, err, loaded) = fresh(&["run", "a.velt"], "always");
    assert!(!loaded, "{err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hi 2\n", "{err}");
}

/// A toolchain's unit is none of `velt dev`'s: its start says nothing of units, as no command does that wasn't asked
/// (`VELT_UNITS_SAY`).
#[test]
fn velt_dev_says_nothing_of_a_toolchain_s_unit() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let (work, home) = (tmp.path().join("work"), tmp.path().join("home"));
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("main.velt"), "console.log(1);\n").unwrap();
    let out = prefix.join("lib").join("std-unit");
    let args = ["cache", "std-unit", "--out", &*out.to_string_lossy()];
    let off = [("VELT_BUILD_CACHE", "off")];
    assert!(velt_with(&prefix, &work, &home, &args, &off)
        .status
        .success());
    let cache = home.join("cache").to_string_lossy().into_owned();
    let said = |args: &[&str], more: &[(&str, &str)]| {
        let env = [
            &[
                ("VELT_BUILD_CACHE", cache.as_str()),
                ("VELT_CACHE_WARM", "off"),
            ],
            more,
        ]
        .concat();
        let o = velt_with(&prefix, &work, &home, args, &env);
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        (out, String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let host = ["dev", "--host", "main.velt"];
    let (out, err) = said(&host, &[]);
    assert_eq!(out, "1\n", "{err}");
    assert!(!err.contains("velt-units"), "{err}");
    // (The unit is there, and a start that is asked counts.)
    let (_, err) = said(&host, &[("VELT_UNITS_SAY", "1")]);
    assert!(err.contains("velt-units: the check took"), "{err}");
}
