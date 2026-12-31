//! A version built ahead (`velt dev`, `src/dev/ahead.rs`) of a program with C code.

use super::*;

/// A version that `velt dev` builds beside the running one, before it is known what becomes of it, runs
/// nothing of the user's: it ends when it meets C code, whose library's constructor may do anything. A
/// program that has C code starts none.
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
    let home = home_with_the_c_runtime(dir.path());
    // Saved long ago: what was written just before the start may be a save during the first build, which builds
    // again at once, and that build would take the first save below with it.
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for file in std::fs::read_dir(dir.path().join("tiny/native")).unwrap() {
        let file = std::fs::File::options()
            .write(true)
            .open(file.unwrap().path());
        file.unwrap().set_modified(long_ago).unwrap();
    }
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
