//! The engine of regular expressions as a prebuilt hook module (velt_common `std_hooks/prebuilt.rs`,
//! `REGEX`): a debug build that finds its object calls it, a release build compiles the engine into the
//! program, and both print what a build without the object prints. And what no object may do: a hook
//! borrows its strings, so an engine that keeps the pattern it is given is refused, by name.

use std::path::{Path, PathBuf};
use std::process::Output;

mod dev_takes_it;
mod no_window;
// Its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

/// A pattern longer than a string holds in place, made by a call and gone after it: the regex, its
/// copies and its answers don't need it. A subject that isn't ASCII, one that fails to compile.
const PROGRAM: &str = r#"function made(word: string): RegExp {
  const pattern = `(?<all>${word.repeat(3)})|[0-9]+[a-z]*(?<tail>-[a-zé]+)?`;
  return new RegExp(pattern, "gi");
}

function refused(pattern: string): string {
  try {
    return new RegExp(pattern).source;
  } catch (e) {
    return `${e}`;
  }
}

const kept: string[] = [];
for (let i = 0; i < 200; i++) {
  const re = made("a-long-word");
  kept.push("x".repeat(20 + (i % 50)));
  const copy = new RegExp(re);
  const text = "é 12ab-é A-LONG-WORDa-long-worda-long-word 7";
  const found = [...text.matchAll(copy)].map((m) => `${m.index}${m.groups?.tail ?? ""}`);
  const line = `${found} ${text.replace(re, "<$<tail>>")} ${text.split(re).length} ${re.source.length}`;
  if (i == 199) console.log(line, re.test(text), re.lastIndex);
}
console.log(kept.every((k, i) => k.length == 20 + (i % 50)));
console.log(refused("(a group that is not closed at all"));
"#;

/// As Node prints it.
const OUT: &str = r"2-é,9,43 é <-é> <> <> 10 72 true 8
true
SyntaxError: Invalid regular expression: /(a group that is not closed at all/: Unterminated group
";

fn std_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std")
}

/// `velt <args>` in `dir`, with the std at `std`, the build cache `dir/cache` and the stats of the std
/// cache; `env` adds variables.
fn velt(dir: &Path, std: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_STD", std)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_DEBUG_ALLOC", "1")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const FOUND: &str = "std/text/regex/engine: object found";

#[test]
fn a_program_with_a_regex_calls_the_engine_s_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    type Run<'a> = (&'a [&'a str], &'a [(&'a str, &'a str)], bool);
    let runs: [Run; 4] = [
        (&["run", "a.velt"], &[("VELT_PREBUILT_HOOKS", "0")], false),
        (
            &["run", "a.velt"],
            &[("VELT_PREBUILT_HOOKS", "fill")],
            false,
        ),
        (&["run", "a.velt"], &[], true),
        (&["run", "--release", "a.velt"], &[], false),
    ];
    for (args, env, object) in runs {
        let o = velt(dir, &std_root(), args, env);
        let err = text(&o.stderr);
        assert!(o.status.success(), "{args:?} {env:?}: {err}");
        assert_eq!(text(&o.stdout), OUT, "{args:?} {env:?}");
        assert_eq!(err.contains(FOUND), object, "{args:?} {env:?}: {err}");
        assert!(!err.contains("debug-alloc:"), "{args:?} {env:?}: {err}");
    }
    std::fs::rename(dir.join("a.velt"), dir.join("main.velt")).unwrap();
    dev_takes_it::dev_takes_it(dir, |l| l.contains(FOUND), OUT);
}

#[test]
fn an_engine_that_keeps_its_pattern_has_no_object() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let std = dir.join("std");
    wasm_tools::copy_dir(&std_root(), &std);
    let engine = std.join("text/regex/engine.velt");
    let src = std::fs::read_to_string(&engine).unwrap();
    let keeps = src.replace("pattern.clone(), flags.clone()", "pattern, flags");
    assert_ne!(src, keeps);
    std::fs::write(&engine, keeps).unwrap();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    // The program is right without the object, whose build says why there is none.
    let fill = [("VELT_PREBUILT_HOOKS", "fill")];
    let o = velt(dir, &std, &["run", "a.velt"], &fill);
    let err = text(&o.stderr);
    assert!(o.status.success(), "{err}");
    assert_eq!(text(&o.stdout), OUT);
    let why = "`std/text/regex/engine::regexOpen` keeps its parameter 1";
    assert!(err.contains(why), "{err}");
    let again = text(&velt(dir, &std, &["run", "a.velt"], &[]).stderr);
    assert!(!again.contains(FOUND), "{again}");
}
