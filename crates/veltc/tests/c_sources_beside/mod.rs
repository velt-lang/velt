//! The C libraries of a program begun beside its check (`src/native/ahead.rs`).

use super::*;

/// The libraries are begun beside the check: a program that doesn't pass it says what it always said, and
/// nothing of a C file that is wrong too.
#[test]
fn a_program_with_errors_says_nothing_of_its_c_sources() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    let good = std::fs::read_to_string(tiny.join("native/tiny.c")).unwrap();
    let main = app.join("src/main.velt");
    std::fs::write(&main, format!("{MAIN}const wrong: string = 1;\n")).unwrap();
    std::fs::write(tiny.join("native/tiny.c"), "int nope\n").unwrap();
    for args in [&["run"][..], &["build", "--release"]] {
        let o = velt(&app, &home, &[], args);
        let out = text(&o);
        assert!(!o.status.success(), "{out}");
        assert!(out.contains("mismatched types"), "{out}");
        assert!(!out.contains("tiny.c"), "{out}");
    }
    // The program mended, it is told of the C file.
    std::fs::write(&main, MAIN).unwrap();
    let out = text(&velt(&app, &home, &[], &["run"]));
    assert!(out.contains("compiling `native/tiny.c`"), "{out}");
    // And that mended, the library a stopped build had begun is whole.
    std::fs::write(tiny.join("native/tiny.c"), good).unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "42\n4\n9\n");
    let left = std::fs::read_dir(tiny.join("target/velt-native")).unwrap();
    let left: Vec<_> = (left.flatten().map(|e| e.file_name()))
        .filter(|n| n.to_string_lossy().contains(".tmp"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// `--timings` has a line for them, and one for how long they took beside the check: only a build that began
/// them there has that.
#[test]
fn timings_say_how_long_c_sources_took() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let o = ok(velt(&app, &home, &[], &["build", "--timings"]));
    let out = text(&o);
    let at = out.find("velt: c sources").expect(&out);
    let beside = out[at..].lines().nth(1).unwrap();
    assert!(beside.contains("beside"), "{out}");
}

/// The host built for a possible next version may neither compile nor load a library.
/// Look for the first thing a compile creates, its bundle lock, even if it is stopped.
#[test]
fn an_ahead_host_starts_no_c_build() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["dev", "--host", "src/main.velt"])
        .env("VELT_HOME", home)
        .env("VELT_DEV_QUIET", "1")
        .current_dir(&app)
        .output()
        .unwrap();
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).is_empty(), "{}", text(&o));
    assert!(!dir.path().join("tiny/target/velt-native").exists());
}

#[test]
fn a_package_without_permission_starts_no_c_build() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    package(&dir.path().join("tiny"), &native(""));
    let user = dir.path().join("app");
    app(&user, "", "{ path: \"../tiny\" }");
    let o = velt(&user, &home, &[], &["build"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("allowNative"), "{}", text(&o));
    assert!(!dir.path().join("tiny/target/velt-native").exists());
}

/// The first build makes the library in the package's `target`, a new entry of a directory it had listed:
/// the second one has nothing to do all the same, and so where `target` was there already, cargo's say.
#[test]
fn the_library_a_build_makes_is_no_change_for_the_next() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let target = dir.path().join("tiny/target");
    let build = || text(&ok(velt(&app, &home, &[], &["build", "-v"])));
    let unchanged = "unchanged: nothing to compile";
    for of_another in [false, true] {
        if of_another {
            std::fs::remove_dir_all(&target).unwrap();
            std::fs::remove_dir_all(app.join("target")).unwrap();
            std::fs::create_dir_all(target.join("debug")).unwrap();
        }
        let first = build();
        assert!(!first.contains(unchanged), "{first}");
        assert!(target.join("velt-native").is_dir());
        let second = build();
        assert!(second.contains(unchanged), "built again: {second}");
    }
    // That it isn't an entry of the listing doesn't mean nobody looks for the library.
    std::fs::remove_dir_all(target.join("velt-native")).unwrap();
    build();
    assert!(target.join("velt-native").is_dir());
    assert_eq!(run_host(&app, &home, &[], false), "42\n4\n9\n");
}

/// A changed C source has the library made and the program linked again, not compiled; and the build after
/// that has nothing to do.
#[test]
fn after_a_changed_c_source_the_program_is_linked_again_once() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let build = || text(&ok(velt(&app, &home, &[], &["build", "-v", "-o", "made"])));
    let unchanged = "unchanged: nothing to compile";
    let made = || {
        std::fs::metadata(app.join(format!("made{}", std::env::consts::EXE_SUFFIX)))
            .unwrap()
            .modified()
            .unwrap()
    };
    build();
    for (offset, answer) in [(100, "142"), (200, "242")] {
        std::fs::write(dir.path().join("tiny/native/tiny.c"), source(offset)).unwrap();
        let changed = build();
        assert!(changed.contains(unchanged), "{changed}");
        let linked = made();
        let after = build();
        assert!(after.contains(unchanged), "compiled again: {after}");
        assert_eq!(made(), linked, "linked again: {after}");
        assert_eq!(
            run_host(&app, &home, &[], false),
            format!("{answer}\n4\n9\n")
        );
    }
    // What the stamp says of the program's own files counts as before.
    let main = app.join("src/main.velt");
    std::fs::write(&main, MAIN.replace("81", "64")).unwrap();
    assert!(!build().contains(unchanged));
    assert_eq!(run_host(&app, &home, &[], false), "242\n4\n8\n");
}

/// No file below `dir` has the path `place` in it, nor the home directory of whoever built it.
fn no_file_names(dir: &Path, place: &Path) {
    let home = std::env::home_dir().filter(|home| home.components().count() > 1);
    let names: Vec<Vec<u8>> = (home.iter().map(|home| home.as_path()).chain([place]))
        .flat_map(|path| {
            let text = path.to_string_lossy().into_owned();
            [text.replace('\\', "/"), text].map(String::into_bytes)
        })
        .collect();
    let (mut work, mut files) = (vec![dir.to_path_buf()], 0);
    while let Some(dir) = work.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                work.push(path);
                continue;
            }
            files += 1;
            let bytes = std::fs::read(&path).unwrap();
            for name in &names {
                let has = bytes.windows(name.len()).any(|part| part == name);
                assert!(
                    !has,
                    "{} has {}",
                    path.display(),
                    String::from_utf8_lossy(name)
                );
            }
        }
    }
    assert!(files > 2, "a bundle has more files than {files}");
}

/// A second checkout takes the library the first one built, by its contents: no zig is there to build it.
/// Another text is another library.
#[test]
fn another_checkout_builds_no_library_again() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    // (A check against the headers would run zig in each checkout.)
    let unchecked = native("").replace("headers: [\"native/tiny.h\"]", "unchecked: true");
    let checkout = |name: &str| {
        let root = dir.path().join(name);
        package(&root.join("tiny"), &unchecked);
        let by = "{ path: \"../tiny\" }";
        app(&root.join("app"), "allowNative: [\"tiny\"], ", by);
        // A text no other test has.
        std::fs::write(root.join("tiny/native/tiny.c"), source(7000)).unwrap();
        root
    };
    let cache = dir.path().join("cache").to_string_lossy().into_owned();
    let own = [("VELT_BUILD_CACHE", cache.as_str())];
    let no_zig = [own[0], ("VELT_ZIG", "/velt-test/no-such-zig")];
    // Whatever the first one's environment asks clang for isn't in the library that others take.
    let steered = [own[0], ("CCC_OVERRIDE_OPTIONS", "# +-UANSWER +-DANSWER=1")];
    let (first, second) = (checkout("first"), checkout("second"));
    let says = "7042\n4\n9\n";
    assert_eq!(run_host(&first.join("app"), &home, &steered, false), says);
    for _ in 0..2 {
        assert_eq!(run_host(&second.join("app"), &home, &no_zig, false), says);
    }
    no_file_names(&second.join("tiny/target"), dir.path());
    // What its author publishes is built, not taken; and what was built is there for a program too.
    let build = |env| velt(&second.join("tiny"), &home, env, &["native", "build"]);
    let o = build(&no_zig[..]);
    assert!(
        !o.status.success() && text(&o).contains("no-such-zig"),
        "{}",
        text(&o)
    );
    ok(build(&own[..]));
    ok(build(&no_zig[..]));
    assert_eq!(run_host(&second.join("app"), &home, &no_zig, false), says);
    std::fs::write(second.join("tiny/native/tiny.c"), source(8000)).unwrap();
    let app = second.join("app");
    let o = velt(&app, &home, &no_zig, &["run"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("no-such-zig"), "{}", text(&o));
    assert_eq!(run_host(&app, &home, &own, false), "8042\n4\n9\n");
    assert_eq!(run_host(&first.join("app"), &home, &no_zig, false), says);
}

/// C files saved just before `velt dev` starts are what its first build read: it doesn't build again for them, and
/// the first change is the one that is saved then.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn c_files_saved_just_before_the_start_are_no_change() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let app = project(dir.path());
    let says = |what: &str| {
        let text = format!("import {{ len }} from \"tiny\";\n\nasync function main() {{\n  console.log(\"{what}\", len(\"four\"));\n  await sleep(1000000000);\n}}\n");
        std::fs::write(app.join("main.velt"), text).unwrap();
    };
    says("one");
    let home = home_with_the_c_runtime(dir.path());
    for file in std::fs::read_dir(dir.path().join("tiny/native")).unwrap() {
        let file = file.unwrap().path();
        let text = std::fs::read(&file).unwrap();
        std::fs::write(&file, text).unwrap();
    }
    let env = [("VELT_HOME", home.to_str().unwrap())];
    let dev = reload_support::Dev::start_with_env(&app, &["-v"], &env);
    let ok = |r: Result<std::time::Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    ok(dev.wait_stderr(reload_support::Mark::default(), "velt dev: started"));
    let at = dev.mark();
    says("two");
    ok(dev.wait_stderr(at, "velt dev: changed:"));
    let changed = dev.stderr_since(at);
    assert!(
        !changed
            .iter()
            .any(|l| l.contains("changed:") && l.contains("tiny")),
        "{changed:?}"
    );
}
