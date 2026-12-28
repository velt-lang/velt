//! A package that ships a C library as `sources` (docs/internals/design/c-ffi.md "Where libraries
//! come from"): `velt native build` compiles it with the pinned zig, reproducibly and for other
//! targets, debug builds link the shared library, release builds the static one, `velt dev` loads
//! it, and those who install the published package need no zig. These tests need `VELT_ZIG` (a zig
//! of the pinned version, `velt_toolchain::zig::VERSION`), so they never download it; without it
//! they say so and pass. What needs no zig is unit-tested in `vpm::native` and
//! `vpm::manifest::read`.

use std::path::{Path, PathBuf};
use std::process::Output;

mod c_source_platforms;
mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;
mod velt_cli;
mod zig_env;
mod zig_home;

const HEADER: &str = "#include <stddef.h>\n\nint tiny_answer(void);\nsize_t tiny_len(const char *s);\ndouble tiny_root(double x);\nconst char *tiny_built(void);\n";

/// `ANSWER` comes from the manifest's `defines`, and the rest from the C library and libm.
/// `tiny_built` holds the source's path and the clock, which a build must not let in, and `stat` is
/// a part of glibc that zig compiles into the library, with paths of its own; a division of complex
/// numbers brings zig's runtime, which has some too.
fn source(answer_offset: i32) -> String {
    format!(
        "#include \"tiny.h\"\n#include \"tiny_more.inc\"\n#include <math.h>\n#include <string.h>\n#include <sys/stat.h>\n\nint tiny_answer(void) {{ return ANSWER + MORE + {answer_offset}; }}\nsize_t tiny_len(const char *s) {{ return strlen(s); }}\ndouble tiny_root(double x) {{ return sqrt(x); }}\nconst char *tiny_built(void) {{ return __FILE__ \" \" __DATE__ \" \" __TIME__; }}\nint tiny_is_there(const char *path) {{ struct stat s; return stat(path, &s) == 0; }}\ndouble _Complex tiny_ratio(double _Complex a, double _Complex b) {{ return a / b; }}\n"
    )
}

const LIB: &str = "import { CString } from \"velt/ffi\";\n\ndeclare c(\"tiny\") function tiny_answer(): i32;\ndeclare c(\"tiny\") function tiny_len(s: CString): usize;\ndeclare c(\"tiny\") function tiny_root(x: f64): f64;\n\nexport function answer(): i32 {\n  // SAFETY: it takes nothing and reads nothing.\n  return unsafe { tiny_answer() };\n}\n\nexport function len(s: string): usize {\n  // SAFETY: a CString is NUL-terminated.\n  return unsafe { tiny_len(new CString(s)) };\n}\n\nexport function root(x: f64): f64 {\n  // SAFETY: it reads only its argument.\n  return unsafe { tiny_root(x) };\n}\n";

const MAIN: &str = "import { answer, len, root } from \"tiny\";\n\nfunction main() {\n  console.log(answer());\n  console.log(len(\"four\"));\n  console.log(root(81));\n}\n";

const TARGETS: &str = "targets: [\"x86_64-unknown-linux-gnu\", \"aarch64-unknown-linux-gnu\", \"x86_64-apple-darwin\", \"aarch64-apple-darwin\", \"x86_64-pc-windows-msvc\", \"aarch64-pc-windows-msvc\"]";

fn native(extra: &str) -> String {
    format!(", native: {{ {extra}c: {{ tiny: {{ sources: [\"native/tiny.c\"], headers: [\"native/tiny.h\"], defines: {{ ANSWER: \"40\" }} }} }} }}")
}

/// The package `tiny` at `dir` (fields `manifest` after its version).
fn package(dir: &Path, manifest: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("native")).unwrap();
    std::fs::write(
        dir.join("package.velt"),
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"tiny\", version: \"0.1.0\"{manifest} }};\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/lib.velt"), LIB).unwrap();
    std::fs::write(dir.join("native/tiny.h"), HEADER).unwrap();
    std::fs::write(dir.join("native/tiny.c"), source(0)).unwrap();
    std::fs::write(dir.join("native/tiny_more.inc"), "#define MORE 2\n").unwrap();
}

/// A program depending on `dependency` (a manifest's entry), with `allow` among its fields.
fn app(dir: &Path, allow: &str, dependency: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("package.velt"),
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{\n  name: \"app\",\n  version: \"0.1.0\",\n  {allow}dependencies: {{ tiny: {dependency} }},\n}};\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.velt"), MAIN).unwrap();
}

/// `dir/tiny` and `dir/app`, which allows it by path.
fn project(dir: &Path) -> PathBuf {
    package(&dir.join("tiny"), &native(""));
    let app_dir = dir.join("app");
    app(
        &app_dir,
        "allowNative: [\"tiny\"], ",
        "{ path: \"../tiny\" }",
    );
    app_dir
}

fn velt(dir: &Path, home: &Path, envs: &[(&str, &str)], args: &[&str]) -> Output {
    let mut c = velt_cli::command();
    c.args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env_remove("VELT_REGISTRY_TOKEN");
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[track_caller]
fn ok(o: Output) -> Output {
    assert!(o.status.success(), "{}", text(&o));
    o
}

/// The zig to build with: [`zig_env::zig`].
fn zig() -> Option<PathBuf> {
    zig_env::zig("build C sources")
}

fn run_host(app: &Path, home: &Path, envs: &[(&str, &str)], release: bool) -> String {
    let mut args = vec!["run"];
    if release {
        args.push("--release");
    }
    let o = ok(velt(app, home, envs, &args));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Debug links the shared library, release the static one, and `velt dev` loads it.
#[test]
fn a_package_s_c_sources_build_and_link_in_every_mode() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    // A check needs no library built, and lists where this one comes from.
    let o = ok(velt(&app, &home, &[], &["check"]));
    assert!(
        text(&o).contains("tiny (built from native/tiny.c; headers checked)"),
        "{}",
        text(&o)
    );
    let bundles = dir.path().join("tiny/target/velt-native");
    assert!(!bundles.exists(), "`velt check` built the library");

    let expected = "42\n4\n9\n";
    assert_eq!(run_host(&app, &home, &[], false), expected);
    assert_eq!(run_host(&app, &home, &[], true), expected);
    let host = host_triple(&bundles);
    let meta: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(bundles.join(&host).join("native.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(meta["package"], "tiny");
    assert!(meta["c"]["tiny"]["shared"].is_string(), "{meta}");

    // The release executable holds the library: it runs with the bundle gone.
    let exe = dir.path().join(if cfg!(windows) {
        "tiny-app.exe"
    } else {
        "tiny-app"
    });
    let out = exe.to_str().unwrap();
    ok(velt(&app, &home, &[], &["build", "--release", "-o", out]));
    std::fs::rename(&bundles, bundles.with_extension("gone")).unwrap();
    let o = no_window::command(&exe).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), expected, "{}", text(&o));
    std::fs::rename(bundles.with_extension("gone"), &bundles).unwrap();

    // `velt dev` finds the library's functions in what it loaded.
    std::fs::write(app.join("main.velt"), MAIN).unwrap();
    let env = [("VELT_HOME", home.to_str().unwrap())];
    let dev = reload_support::Dev::start_with_env(&app, &[], &env);
    dev.wait_stdout(reload_support::Mark::default(), "9")
        .unwrap_or_else(|e| panic!("{e}"));
}

/// A version that `velt dev` builds beside the running one, before it is known what becomes of it, runs
/// nothing of the user's: it ends when it meets C code, whose library's constructor may do anything. A
/// program that has C code starts none.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_version_built_ahead_loads_no_c_library() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let app = project(dir.path());
    let mark = dir.path().join("began.txt");
    let began = || {
        std::fs::read_to_string(&mark)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let source = format!(
        "{}#include <stdio.h>\n__attribute__((constructor)) static void began(void) {{\n  FILE *f = fopen(\"{}\", \"a\");\n  if (f) {{ fputs(\"began\\n\", f); fclose(f); }}\n}}\n",
        source(0),
        mark.display().to_string().replace('\\', "/")
    );
    std::fs::write(dir.path().join("tiny/native/tiny.c"), source).unwrap();
    // The program, with C code or without, and a class of its own for each version.
    let program = |n: u32, c: bool, says: &str| {
        let (import, call) = match c {
            true => ("import { answer } from \"tiny\";\n", ", answer()"),
            false => ("", ""),
        };
        let text = format!("{import}class V{n} {{}}\n\nasync function main() {{\n  console.log({says}{call});\n  await sleep(1000000000);\n}}\n");
        std::fs::write(app.join("main.velt"), text).unwrap();
    };
    program(1, false, "\"one\"");
    let home = dir.path().join("home");
    let env = [
        ("VELT_HOME", home.to_str().unwrap()),
        ("VELT_DEV_AHEAD", "on"),
        ("VELT_DEV_HANDS", "off"),
    ];
    let dev = reload_support::Dev::start_with_env(&app, &["-v"], &env);
    let ok = |r: Result<std::time::Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
    let first = reload_support::Mark::default();
    ok(dev.wait_stderr(first, "velt dev: started"));
    const BESIDE: &str = "main changed: the next version starts beside this one";

    // It adds the library, and doesn't build.
    let at = dev.mark();
    program(2, true, "two");
    ok(dev.wait_stderr(at, "velt dev: build failed"));
    ok(dev.wait_stderr(at, BESIDE));
    assert_eq!(began(), 0, "{:?}", dev.stderr_since(at));

    // It builds: loaded by the running version, which looks whether it can take the change, and by the
    // one that runs then. Not by the one built ahead, which ended before.
    let at = dev.mark();
    program(3, true, "\"three\"");
    ok(dev.wait_stderr(at, "velt dev: restarted"));
    ok(dev.wait_stderr(at, "velt dev: the version built ahead did not build: again"));
    dev.wait_stdout(at, "three 42")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(began(), 2, "{:?}", dev.stderr_since(at));

    let at = dev.mark();
    program(4, true, "four");
    ok(dev.wait_stderr(at, "velt dev: build failed"));
    let why = "doesn't start beside this one: the program has C code";
    ok(dev.wait_stderr(at, why));
    assert_eq!(began(), 2, "{:?}", dev.stderr_since(at));
}

/// A program with C code is handed over as others are: the process that runs it loads the library itself, as
/// often as one that builds the program does.
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
#[test]
fn a_program_with_c_code_is_handed_over() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let app = project(dir.path());
    let mark = dir.path().join("began.txt");
    let began = || {
        std::fs::read_to_string(&mark)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let source = format!(
        "{}#include <stdio.h>\n__attribute__((constructor)) static void began(void) {{\n  FILE *f = fopen(\"{}\", \"a\");\n  if (f) {{ fputs(\"began\\n\", f); fclose(f); }}\n}}\n",
        source(0),
        mark.display().to_string().replace('\\', "/")
    );
    std::fs::write(dir.path().join("tiny/native/tiny.c"), source).unwrap();
    let program = |says: &str| {
        let text = format!("import {{ answer }} from \"tiny\";\nasync function main() {{\n  console.log(\"{says}\", answer());\n  await sleep(1000000000);\n}}\n");
        std::fs::write(app.join("main.velt"), text).unwrap();
    };
    let home = dir.path().join("home");
    let mut loads = vec![];
    for hands in ["off", "on"] {
        std::fs::write(&mark, "").unwrap();
        program("one");
        let env = [
            ("VELT_HOME", home.to_str().unwrap()),
            ("VELT_DEV_HANDS", hands),
        ];
        let dev = reload_support::Dev::start_with_env(&app, &["-v"], &env);
        let ok = |r: Result<std::time::Instant, String>| r.unwrap_or_else(|e| panic!("{e}"));
        ok(dev.wait_stderr(reload_support::Mark::default(), "velt dev: started"));
        for says in ["two", "three"] {
            let at = dev.mark();
            program(says);
            ok(dev.wait_stderr(at, "velt dev: restarted"));
            dev.wait_stdout(at, &format!("{says} 42"))
                .unwrap_or_else(|e| panic!("{e}"));
            let said = dev.stderr_since(at);
            let handed = said
                .iter()
                .any(|l| l.contains("runs the version handed over"));
            assert_eq!(handed, hands == "on", "{said:?}");
            if handed {
                ok(dev.wait_stderr(at, "velt dev: the version handed over is checked"));
            }
        }
        loads.push(began());
    }
    assert_eq!(loads, [3, 3]);
}

/// A zig that builds nothing: it writes the files it is asked for, and fails while a file `fail` is
/// beside it.
#[cfg(unix)]
const EMPTY_ZIG: &str = r#"#!/bin/sh
[ "$1" = version ] && { echo 0.17.1; exit 0; }
[ -e "$(dirname "$0")/fail" ] && exit 1
[ "$1" = ar ] && { : > "$3"; exit 0; }
while [ $# -gt 0 ]; do
  case "$1" in
    -o) : > "$2" ;;
    -MF) echo "deps: native/one.c" > "$2" ;;
  esac
  shift
done
"#;

/// zig builds a target's C runtime with the first library for it, minutes for Windows: `velt` says so
/// before, for each target, until one was built with the cache there is (#6856).
#[cfg(unix)]
#[test]
fn the_first_library_for_a_target_is_said_to_take_longer() {
    use std::os::unix::fs::PermissionsExt;
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let zig = dir.path().join("bin/zig");
    std::fs::create_dir_all(dir.path().join("bin")).unwrap();
    std::fs::write(&zig, EMPTY_ZIG).unwrap();
    std::fs::set_permissions(&zig, std::fs::Permissions::from_mode(0o755)).unwrap();
    let one = dir.path().join("one");
    std::fs::create_dir_all(one.join("src")).unwrap();
    std::fs::create_dir_all(one.join("native")).unwrap();
    std::fs::write(one.join("package.velt"), "export const pkg: Package = { name: \"one\", version: \"0.1.0\", native: { c: { one: { sources: [\"native/one.c\"], unchecked: true } } } };\n").unwrap();
    std::fs::write(one.join("src/lib.velt"), "export const n = 1;\n").unwrap();
    let build = |target: &str, source: &str| {
        std::fs::write(one.join("native/one.c"), source).unwrap();
        let args = ["native", "build", "--target", target];
        velt(&one, &home, &[("VELT_ZIG", zig.to_str().unwrap())], &args)
    };
    let first = |o: &Output, target: &str| {
        text(o).contains(&format!(
            "Building the C runtime for {target}, kept for later builds"
        ))
    };
    let (linux, arm) = ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu");
    // One that failed leaves nothing for later ones.
    let fail = dir.path().join("bin/fail");
    std::fs::write(&fail, "").unwrap();
    let o = build(linux, "int a;");
    assert!(!o.status.success() && first(&o, linux), "{}", text(&o));
    std::fs::remove_file(&fail).unwrap();
    let o = ok(build(linux, "int a;"));
    assert!(first(&o, linux), "{}", text(&o));
    let o = ok(build(linux, "int b;"));
    assert!(!text(&o).contains("C runtime"), "{}", text(&o));
    let o = ok(build(arm, "int b;"));
    assert!(first(&o, arm), "{}", text(&o));
    // The cache removed: built again.
    std::fs::remove_dir_all(home.join("cache/zig")).unwrap();
    let o = ok(build(linux, "int c;"));
    assert!(first(&o, linux), "{}", text(&o));
}

/// The one directory under `bundles`, a build's target.
fn host_triple(bundles: &Path) -> String {
    let entries = std::fs::read_dir(bundles).unwrap();
    let dirs: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(dirs.len(), 1, "{dirs:?}");
    dirs.into_iter().next().unwrap()
}

/// What the build's key covers: a changed source, a header the manifest doesn't name, and the
/// manifest's definitions each reach the program in debug and release builds, whether or not the
/// program's own files changed. An unchanged build runs no zig, and still links the library.
#[test]
fn a_changed_source_rebuilds_and_an_unchanged_one_does_not() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    for release in [false, true] {
        assert_eq!(run_host(&app, &home, &[], release), "42\n4\n9\n");
    }

    // No zig to run: everything below would fail if a build looked for one.
    let no_zig = [("VELT_ZIG", "/velt-test/no-such-zig")];
    for release in [false, true] {
        assert_eq!(
            run_host(&app, &home, &no_zig, release),
            "42\n4\n9\n",
            "an unchanged build ran zig or lost its library (release: {release})"
        );
    }
    // A bundle gone is built again, though nothing else changed.
    let bundles = tiny.join("target/velt-native");
    std::fs::remove_dir_all(bundles.join(host_triple(&bundles))).unwrap();
    let o = velt(&app, &home, &no_zig, &["run", "--release"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("no-such-zig"), "{}", text(&o));
    assert_eq!(run_host(&app, &home, &[], true), "42\n4\n9\n");

    std::fs::write(tiny.join("native/tiny.c"), source(100)).unwrap();
    for release in [false, true] {
        assert_eq!(run_host(&app, &home, &[], release), "142\n4\n9\n");
    }
    std::fs::write(tiny.join("native/tiny_more.inc"), "#define MORE 3\n").unwrap();
    for release in [false, true] {
        assert_eq!(run_host(&app, &home, &[], release), "143\n4\n9\n");
    }
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    std::fs::write(
        tiny.join("package.velt"),
        manifest.replace("ANSWER: \"40\"", "ANSWER: \"50\""),
    )
    .unwrap();
    for release in [false, true] {
        assert_eq!(run_host(&app, &home, &[], release), "153\n4\n9\n");
    }
}

/// A source that doesn't compile is an error naming the file, and leaves the old bundle.
#[test]
fn a_source_that_does_not_compile_says_so() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::write(
        tiny.join("native/tiny.c"),
        "int tiny_answer(void) { nope }\n",
    )
    .unwrap();
    let o = velt(&app, &home, &[], &["run"]);
    let out = text(&o);
    assert!(!o.status.success(), "{out}");
    assert!(out.contains("package `tiny`, C library `tiny`"), "{out}");
    assert!(out.contains("compiling `native/tiny.c`"), "{out}");
    assert!(out.contains("nope"), "{out}");
    std::fs::remove_file(tiny.join("native/tiny.c")).unwrap();
    let out = text(&velt(&app, &home, &[], &["run"]));
    assert!(
        out.contains("source `native/tiny.c` is not in the package"),
        "{out}"
    );
}

/// The header check reads a package's own `headers`, with the library's `defines`.
#[test]
fn declarations_are_checked_against_the_package_s_headers() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    let wrong = LIB
        .replace("tiny_answer(): i32", "tiny_answer(): i64")
        .replace("answer(): i32", "answer(): i64");
    std::fs::write(tiny.join("src/lib.velt"), wrong).unwrap();
    let o = velt(&app, &home, &[], &["check"]);
    let out = text(&o);
    assert!(!o.status.success(), "{out}");
    assert!(
        out.contains("C function `tiny_answer` returns `int`"),
        "{out}"
    );

    // The same declaration is right where the library's `defines` make the header say so.
    std::fs::write(
        tiny.join("native/tiny.h"),
        format!(
            "#ifdef WIDE\nlong long tiny_answer(void);\n#else\nint tiny_answer(void);\n#endif\n{}",
            HEADER.replace("int tiny_answer(void);\n", "")
        ),
    )
    .unwrap();
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    std::fs::write(
        tiny.join("package.velt"),
        manifest.replace("ANSWER: \"40\"", "ANSWER: \"40\", WIDE: \"1\""),
    )
    .unwrap();
    ok(velt(&app, &home, &[], &["check"]));
}

/// `defines` change what a header declares, so the record holds them: a git dependency whose
/// `defines` changed after its author's check is refused, not run with a wrong signature (here a
/// `long long` result read as `i32`).
#[test]
fn changed_defines_are_refused_from_a_git_dependency() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let tiny = dir.path().join("tiny");
    package(&tiny, &native(""));
    let header = HEADER.replace(
        "int tiny_answer(void);\n",
        "#ifdef WIDE\nlong long tiny_answer(void);\n#else\nint tiny_answer(void);\n#endif\n",
    );
    std::fs::write(tiny.join("native/tiny.h"), header).unwrap();
    let wide = source(0).replace(
        "int tiny_answer(void) { return ANSWER + MORE + 0; }",
        "#ifdef WIDE\nlong long tiny_answer(void) { return 0x100000000LL + ANSWER - 2 + MORE; }\n#else\nint tiny_answer(void) { return ANSWER - 2 + MORE; }\n#endif",
    );
    assert_ne!(wide, source(0));
    std::fs::write(tiny.join("native/tiny.c"), wide).unwrap();
    ok(velt(&tiny, &home, &[], &["native", "headers"]));
    git(&tiny, &["init", "-q", "-b", "main"]);
    git(&tiny, &["add", "-A"]);
    git(&tiny, &["commit", "-q", "-m", "checked"]);
    let url = tiny.display().to_string().replace('\\', "/");
    let url = match url.starts_with('/') {
        true => format!("file://{url}"),
        false => format!("file:///{url}"),
    };
    let app_dir = dir.path().join("app");
    let dependency = format!("{{ git: \"{url}\", branch: \"main\" }}");
    let allow = format!("allowNative: [{{ name: \"tiny\", git: \"{url}\" }}], ");
    app(&app_dir, &allow, &dependency);
    let from_source = [("VELT_NATIVE_FROM_SOURCE", "1")];
    let o = ok(velt(&app_dir, &home, &from_source, &["check"]));
    assert!(text(&o).contains("headers checked"), "{}", text(&o));
    assert_eq!(run_host(&app_dir, &home, &from_source, false), "40\n4\n9\n");
    // A later commit adds `WIDE` and keeps the record.
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let widened = manifest.replace("ANSWER: \"40\"", "ANSWER: \"40\", WIDE: \"1\"");
    assert_ne!(manifest, widened);
    std::fs::write(tiny.join("package.velt"), widened).unwrap();
    git(&tiny, &["commit", "-q", "-am", "wide"]);
    let _ = std::fs::remove_file(app_dir.join("velt.lock.json"));
    for args in [&["check"][..], &["run"][..]] {
        let o = velt(&app_dir, &home, &from_source, args);
        let out = text(&o);
        assert!(!o.status.success(), "{args:?}: {out}");
        assert!(
            out.contains("C library `tiny` in package `tiny` has other `defines` or `includes` than its author checked its headers with"),
            "{args:?}: {out}"
        );
    }
}

/// A `declare c const` reads the library's headers with its `defines`, as its sources see them,
/// and a changed define reads the value again though no header changed.
#[test]
fn a_define_changes_a_constant_s_value() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::write(
        tiny.join("native/limit.h"),
        "#ifndef ANSWER\n#define ANSWER 1\n#endif\n#define TINY_LIMIT (ANSWER + 1)\n",
    )
    .unwrap();
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let limited = manifest.replace(
        "headers: [\"native/tiny.h\"]",
        "headers: [\"native/tiny.h\", \"native/limit.h\"]",
    );
    assert_ne!(manifest, limited);
    std::fs::write(tiny.join("package.velt"), &limited).unwrap();
    let lib = format!("{LIB}\ndeclare c const TINY_LIMIT: i32;\n\nexport function limit(): i32 {{\n  return TINY_LIMIT;\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { answer, limit } from \"tiny\";\n\nfunction main() {\n  console.log(answer());\n  console.log(limit());\n}\n",
    )
    .unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "42\n41\n");
    std::fs::write(
        tiny.join("package.velt"),
        limited.replace("ANSWER: \"40\"", "ANSWER: \"50\""),
    )
    .unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "52\n51\n");
}

/// `includes` makes `#include <...>` find a directory under `native/`, for the sources and for
/// the header check alike: the header includes `<limits/answer.h>` and the source
/// `<extra/more.h>`, which neither finds without it; a change in such a header rebuilds.
#[test]
fn includes_find_headers_under_native() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    for d in ["native/inc/limits", "native/vendor/extra"] {
        std::fs::create_dir_all(tiny.join(d)).unwrap();
    }
    std::fs::write(
        tiny.join("native/inc/limits/answer.h"),
        "#define TINY_LIMIT 41\n",
    )
    .unwrap();
    std::fs::write(
        tiny.join("native/vendor/extra/more.h"),
        "#define EXTRA 100\n",
    )
    .unwrap();
    std::fs::write(
        tiny.join("native/tiny.h"),
        format!("#include <limits/answer.h>\n{HEADER}"),
    )
    .unwrap();
    let source = source(0).replace("return ANSWER + MORE + 0;", "return ANSWER + MORE + EXTRA;");
    std::fs::write(
        tiny.join("native/tiny.c"),
        format!("#include <extra/more.h>\n{source}"),
    )
    .unwrap();
    let lib = format!("{LIB}\ndeclare c const TINY_LIMIT: i32;\n\nexport function limit(): i32 {{\n  return TINY_LIMIT;\n}}\n");
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("src/main.velt"),
        "import { answer, limit } from \"tiny\";\n\nfunction main() {\n  console.log(answer());\n  console.log(limit());\n}\n",
    )
    .unwrap();
    // Without `includes`, the header check and the build find neither.
    let o = velt(&app, &home, &[], &["run"]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("answer.h"), "{}", text(&o));
    let manifest = std::fs::read_to_string(tiny.join("package.velt")).unwrap();
    let included = manifest.replace(
        "defines: {",
        "includes: [\"native/inc\", \"native/vendor\"], defines: {",
    );
    assert_ne!(manifest, included);
    std::fs::write(tiny.join("package.velt"), included).unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "142\n41\n");
    std::fs::write(
        tiny.join("native/vendor/extra/more.h"),
        "#define EXTRA 200\n",
    )
    .unwrap();
    assert_eq!(run_host(&app, &home, &[], false), "242\n41\n");
}

/// A source may include only what is under `native/`, which the build is keyed on and the
/// package ships: a header elsewhere in the package (through `-I.`) is refused.
#[test]
fn an_include_outside_native_is_refused() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::create_dir_all(tiny.join("inc")).unwrap();
    std::fs::write(tiny.join("inc/more.h"), "#define EXTRA 1\n").unwrap();
    let source = format!("#include \"inc/more.h\"\n{}", source(0));
    std::fs::write(tiny.join("native/tiny.c"), source).unwrap();
    let o = velt(&app, &home, &[], &["run"]);
    let out = text(&o);
    assert!(!o.status.success(), "{out}");
    assert!(
        out.contains("`native/tiny.c` includes `inc/more.h`, which is outside `native/`"),
        "{out}"
    );
}

fn git(dir: &Path, args: &[&str]) {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
}

/// The bytes of every file of a bundle, by path.
fn bundle_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for sub in ["", "shared", "static"] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in entries.flatten() {
            if e.path().is_file() {
                let name = format!("{sub}/{}", e.file_name().to_string_lossy());
                out.push((name, std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// The format of an object or library file, by its first bytes.
fn format_of(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x7f, b'E', b'L', b'F', ..] => "elf",
        [0xcf, 0xfa, 0xed, 0xfe, ..] => "macho",
        [b'M', b'Z', ..] => "pe",
        [b'!', b'<', b'a', b'r', b'c', b'h', b'>', ..] => "archive",
        _ => "other",
    }
}

/// Every target builds from this machine, and two copies of a package, in other directories and at
/// other times, give the same bytes.
#[test]
fn every_target_cross_builds_reproducibly() {
    let Some(zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    // Two builds here share zig and its cache, so their being the same doesn't show a path of this
    // machine in both.
    let of_this_machine = [
        "first/tiny",
        "elsewhere/deeper",
        zig.parent().and_then(Path::to_str).unwrap(),
        "velt-native",
    ];
    let home = zig_home::home(dir.path());
    let targets = [
        ("x86_64-unknown-linux-gnu", "elf"),
        ("aarch64-unknown-linux-gnu", "elf"),
        ("x86_64-apple-darwin", "macho"),
        ("aarch64-apple-darwin", "macho"),
        ("x86_64-pc-windows-msvc", "pe"),
        ("aarch64-pc-windows-msvc", "pe"),
    ];
    let first = dir.path().join("first/tiny");
    let second = dir.path().join("elsewhere/deeper/tiny");
    package(&first, &native(""));
    package(&second, &native(""));
    for (target, format) in targets {
        let built: Vec<Vec<(String, Vec<u8>)>> = [&first, &second]
            .iter()
            .map(|p| {
                ok(velt(
                    p,
                    &home,
                    &[],
                    &["native", "build", "--target", target],
                ));
                bundle_files(&p.join("target/velt-native").join(target))
            })
            .collect();
        assert_eq!(
            built[0].iter().map(|(n, _)| n).collect::<Vec<_>>(),
            built[1].iter().map(|(n, _)| n).collect::<Vec<_>>(),
            "{target}"
        );
        for ((name, a), (_, b)) in built[0].iter().zip(&built[1]) {
            assert!(a == b, "{target}: `{name}` differs between two builds");
            for path in of_this_machine {
                let holds = a.windows(path.len()).any(|w| w == path.as_bytes());
                assert!(!holds, "{target}: `{name}` holds `{path}`");
            }
        }
        let shared = built[0]
            .iter()
            .find(|(n, _)| n.starts_with("shared/") && !n.ends_with(".dll.lib"))
            .unwrap_or_else(|| panic!("{target} has no shared library"));
        assert_eq!(format_of(&shared.1), format, "{target}: {}", shared.0);
        let has = |prefix: &str, ext: &str| {
            built[0]
                .iter()
                .any(|(n, _)| n.starts_with(prefix) && n.ends_with(ext))
        };
        if target.contains("windows") {
            assert!(has("shared/", ".dll.lib"), "{target}: no import library");
            assert!(!has("static/", ""), "{target}");
        } else {
            assert!(has("static/", ".a"), "{target}: no static library");
        }
    }
}

/// The package published with its bundles to a registry, then added by a program on a machine with
/// no zig: `allowNative` is asked for, the prebuilt library is fetched and verified, and it builds
/// and runs in debug and release. A target nobody published is built from the sources, with zig,
/// unless the user says never.
#[test]
fn a_published_package_needs_no_zig() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let tiny = dir.path().join("tiny");
    package(&tiny, &native(&format!("{TARGETS}, ")));
    let o = ok(velt(&tiny, &home, &[], &["publish"]));
    assert!(
        text(&o).contains("prebuilt library for aarch64-apple-darwin"),
        "{}",
        text(&o)
    );
    // The record holds the digest of the bundled library's header, which the archive ships.
    let record = std::fs::read_to_string(tiny.join("c-headers.json")).unwrap();
    assert!(record.contains("\"native/tiny.h\""), "{record}");
    let index = std::fs::read_to_string(home.join("registry/tiny/index.json")).unwrap();
    for target in ["x86_64-pc-windows-msvc", "aarch64-unknown-linux-gnu"] {
        assert!(index.contains(target), "{index}");
    }

    let no_zig = [("VELT_ZIG", "/velt-test/no-such-zig")];
    let refused = dir.path().join("refused");
    app(&refused, "", "\"0.1.0\"");
    let out = text(&velt(&refused, &home, &no_zig, &["run"]));
    assert!(
        out.contains("package `tiny`") && out.contains("allowNative: [\"tiny\"]"),
        "{out}"
    );

    let user = dir.path().join("user");
    app(&user, "allowNative: [\"tiny\"], ", "\"0.1.0\"");
    assert_eq!(run_host(&user, &home, &no_zig, false), "42\n4\n9\n");
    assert_eq!(run_host(&user, &home, &no_zig, true), "42\n4\n9\n");
    let o = ok(velt(&user, &home, &no_zig, &["install"]));
    assert!(
        text(&o).contains("prebuilt, checksum verified"),
        "{}",
        text(&o)
    );
    let lock = std::fs::read_to_string(user.join("velt.lock.json")).unwrap();
    assert!(lock.contains("x86_64-pc-windows-msvc"), "{lock}");

    // The package's sources are in what was published, so a registry or CI can rebuild it.
    let cached = home.join("cache/packages");
    let sources = find_file(&cached, "tiny.c");
    assert!(sources.is_some() || find_file(&home.join("registry"), "tiny.c").is_some());
    let musl = |envs: &[(&str, &str)]| {
        let args = ["build", "--target", "x86_64-unknown-linux-musl"];
        let o = velt(&user, &home, envs, &args);
        assert!(!o.status.success(), "{}", text(&o));
        text(&o)
    };
    let out = musl(&no_zig);
    assert!(
        out.contains("Building native library of `tiny` 0.1.0 for x86_64-unknown-linux-musl"),
        "{out}"
    );
    assert!(out.contains("no-such-zig"), "{out}");
    let out = musl(&[no_zig[0], ("VELT_NATIVE_FROM_SOURCE", "0")]);
    assert!(
        out.contains("no prebuilt native library for x86_64-unknown-linux-musl"),
        "{out}"
    );
    assert!(out.contains("VELT_NATIVE_FROM_SOURCE=0"), "{out}");
    assert!(!out.contains("no-such-zig"), "{out}");
}

/// C variables (`declare c("tiny") let`, docs/internals/design/c-ffi.md "C variables"): the
/// library's own, which its functions see changed.
const GLOBALS_H: &str = "extern int tiny_counter;\nextern const char *tiny_name;\nextern const int tiny_version;\nextern double tiny_scale;\nextern unsigned char tiny_ready;\nint tiny_get(void);\n";

const GLOBALS_C: &str = "#include \"tiny.h\"\n\nint tiny_counter = 5;\nconst char *tiny_name = \"tiny\";\nconst int tiny_version = 3;\ndouble tiny_scale = 1.5;\nunsigned char tiny_ready = 0;\nint tiny_get(void) { return tiny_counter * 10 + tiny_ready; }\n";

const GLOBALS_LIB: &str = r#"import { Ptr, readCString } from "velt/ffi";

declare c("tiny") let tiny_counter: i32;
declare c("tiny") let tiny_name: Ptr<u8> | null;
declare c("tiny") const tiny_version: i32;
declare c("tiny") let tiny_scale: f64;
declare c("tiny") let tiny_ready: u8;
declare c("tiny") function tiny_get(): i32;

export function run(): string {
  // SAFETY: one thread uses the library's variables, and `tiny_name` points at a string literal.
  unsafe {
    const before = tiny_counter;
    tiny_counter = 41;
    tiny_counter += 1;
    tiny_ready = 7;
    tiny_scale *= 2;
    const name = tiny_name;
    const named = name === null ? "null" : readCString(name);
    tiny_name = null;
    return `${before} ${tiny_get()} ${tiny_version} ${tiny_scale} ${named} ${tiny_name === null}`;
  }
}
"#;

/// `dir/tiny` with C variables and `dir/app` printing what `run` gives.
fn globals_project(dir: &Path) -> PathBuf {
    let app = project(dir);
    let tiny = dir.join("tiny");
    std::fs::write(tiny.join("native/tiny.h"), GLOBALS_H).unwrap();
    std::fs::write(tiny.join("native/tiny.c"), GLOBALS_C).unwrap();
    std::fs::write(tiny.join("src/lib.velt"), GLOBALS_LIB).unwrap();
    let main = "import { run } from \"tiny\";\n\nfunction main() {\n  console.log(run());\n}\n";
    std::fs::write(app.join("src/main.velt"), main).unwrap();
    app
}

/// A package reads and writes its C library's variables in place, in debug (the shared library)
/// and release (the static one), and the library's own code sees what Velt wrote.
#[test]
fn a_package_reads_and_writes_its_c_library_s_variables() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = globals_project(dir.path());
    let o = ok(velt(&app, &home, &[], &["check"]));
    assert!(text(&o).contains("headers checked"), "{}", text(&o));
    let expected = "5 427 3 3 tiny true\n";
    assert_eq!(run_host(&app, &home, &[], false), expected);
    assert_eq!(run_host(&app, &home, &[], true), expected);
}

/// The header check holds a C variable to the header's: its type, `const` for a `let`, and a
/// variable a symbol names (not thread-local, not `static`, not a function).
#[test]
fn c_variables_are_checked_against_the_package_s_headers() {
    let Some(_zig) = zig() else { return };
    let dir = test_dir::TestDir::new();
    let home = zig_home::home(dir.path());
    let app = globals_project(dir.path());
    let tiny = dir.path().join("tiny");
    let header =
        format!("{GLOBALS_H}extern _Thread_local int tiny_local;\nstatic int tiny_own = 1;\n");
    std::fs::write(tiny.join("native/tiny.h"), header).unwrap();
    let wrong = GLOBALS_LIB
        .replace("let tiny_counter: i32", "let tiny_counter: i64")
        .replace("const before = tiny_counter;", "const before = tiny_counter as i32;")
        .replace("tiny_counter = 41;", "tiny_counter = 41;\n    tiny_local = tiny_own + tiny_get_v;")
        .replace("const tiny_version", "let tiny_version")
        .replace(
            "declare c(\"tiny\") function tiny_get(): i32;",
            "declare c(\"tiny\") function tiny_get(): i32;\ndeclare c(\"tiny\") let tiny_local: i32;\ndeclare c(\"tiny\") let tiny_own: i32;\ndeclare c(\"tiny\") const tiny_get_v: i32;\ndeclare c(\"tiny\") const tiny_missing: i32;",
        )
        .replace("${tiny_version}", "${tiny_version + tiny_missing}");
    std::fs::write(tiny.join("src/lib.velt"), wrong).unwrap();
    let o = velt(&app, &home, &[], &["check"]);
    let out = text(&o);
    assert!(!o.status.success(), "{out}");
    for expected in [
        "C variable `tiny_counter` is `int` in tiny.h:1, not the declaration's `i64`",
        "C variable `tiny_version` is `const int` in tiny.h:3, which C doesn't let a program assign",
        "C variable `tiny_local` is thread-local in tiny.h:7",
        "C variable `tiny_own` is `static` in tiny.h:8",
        "C variable `tiny_get_v` is not declared in its library's headers (native/tiny.h)",
        "C variable `tiny_missing` is not declared",
    ] {
        assert!(out.contains(expected), "missing `{expected}` in:\n{out}");
    }
}

/// `environ`, the C library's variable, read in place (no header check: macOS's `<unistd.h>`
/// doesn't declare it).
#[cfg(unix)]
#[test]
fn a_package_reads_the_c_library_s_environ() {
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let app = project(dir.path());
    let tiny = dir.path().join("tiny");
    std::fs::write(
        tiny.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"tiny\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };\n",
    )
    .unwrap();
    let lib = r#"import { Ptr, readCString } from "velt/ffi";

declare c("c") let environ: Ptr<Ptr<u8> | null>;
declare c("c") function memcpy(dst: usize[], src: Ptr<Ptr<u8> | null>, n: usize): Ptr<u8>;

export function variable(name: string): string {
  const entry: usize[] = [0];
  // SAFETY: no thread changes the environment meanwhile: each entry up to the NULL one is a
  // NUL-terminated `NAME=value`, and `entry` has room for the one copied.
  unsafe {
    const at = Ptr.addressOf(environ);
    let i: usize = 0;
    while (true) {
      memcpy(entry, Ptr.at<Ptr<u8> | null>(at + i * 8), 8);
      if (entry[0] == 0) {
        break;
      }
      const text = readCString(Ptr.at<u8>(entry[0]));
      if (text.startsWith(name + "=")) {
        return text.slice(name.length + 1);
      }
      i += 1;
    }
  }
  return "";
}
"#;
    std::fs::write(tiny.join("src/lib.velt"), lib).unwrap();
    let main = "import { variable } from \"tiny\";\n\nfunction main() {\n  console.log(variable(\"VELT_GLOBALS_TEST\"));\n}\n";
    std::fs::write(app.join("src/main.velt"), main).unwrap();
    let envs = [("VELT_GLOBALS_TEST", "from the environment")];
    assert_eq!(
        run_host(&app, &home, &envs, false),
        "from the environment\n"
    );
    assert_eq!(run_host(&app, &home, &envs, true), "from the environment\n");
    // An external global of default visibility; on Windows the import library's pointer to it.
    for (target, global) in [
        (
            "x86_64-unknown-linux-gnu",
            "@\"environ\" = external global i8, align 8",
        ),
        (
            "aarch64-apple-darwin",
            "@\"environ\" = external global i8, align 8",
        ),
        (
            "x86_64-pc-windows-msvc",
            "@\"__imp_environ\" = external global i8, align 8",
        ),
    ] {
        let o = ok(velt(
            &app,
            &home,
            &[],
            &["build", "--emit", "llvm", "--target", target],
        ));
        let ir = String::from_utf8_lossy(&o.stdout);
        assert!(ir.contains(global), "{target}: no `{global}` in\n{ir}");
    }
}

fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let path = e.path();
        if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find_file(&path, name) {
                return Some(found);
            }
        }
    }
    None
}
