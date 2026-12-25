//! A check that starts from std's unit on disk has std's functions without their bodies in source
//! (velt_sema `units/codec/ast_refs.rs`). What it asks of another function's body it asks of the facts
//! the unit noted (`units/body_facts.rs`): it answers as a whole-program check does, message for
//! message.

mod no_window;
mod test_dir;

use std::path::Path;
use std::process::Output;

/// Runs `velt args main.velt` on `src` in `dir`, by units from the unit in `dir/units` or whole.
fn velt(dir: &Path, args: &[&str], src: &str, by_units: bool) -> Output {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg("main.velt")
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_UNITS", if by_units { "2" } else { "off" })
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .env_remove("VELT_UNITS_PACKAGES")
        .output()
        .unwrap()
}

/// The exit code and the messages, without what a check by units says of itself.
fn told(out: &Output) -> (Option<i32>, String) {
    let said = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let own = said.lines().filter(|l| !l.starts_with("velt-units"));
    (out.status.code(), own.collect::<Vec<_>>().join("\n"))
}

/// `velt args` on `src` whole and from the unit on disk, which gives the same: its output whole.
fn same_both_ways(dir: &Path, args: &[&str], src: &str) -> Output {
    let whole = velt(dir, args, src, false);
    let units = velt(dir, args, src, true);
    let said = String::from_utf8_lossy(&units.stderr);
    assert!(
        said.contains("std's unit loaded from disk"),
        "{src}\n{said}"
    );
    assert_eq!(told(&units), told(&whole), "{src}");
    assert_eq!(units.stdout, whole.stdout, "{src}");
    whole
}

/// A directory with std's unit on disk.
fn with_unit() -> test_dir::TestDir {
    let dir = test_dir::TestDir::new();
    let made = velt(dir.path(), &["check"], "console.log(1);\n", true);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    dir
}

/// A std method that reads `this`, called with none: refused, though its body isn't there. One that
/// doesn't read it is called.
#[test]
fn a_std_method_that_reads_this_is_told_without_its_body() {
    let dir = with_unit();
    let refused = [
        "const m = new Map([[\"a\", 1]]);\nconsole.log(m.get.call(null as any, \"a\"));\n",
        "const s = new Set([1]);\nconsole.log(s.has.apply(null as any, [1]));\n",
        "const u = new URLSearchParams(\"a=1\");\nconsole.log(u.get.call(undefined as any, \"a\"));\n",
        "const m = new Map([[\"a\", 1]]);\ntry {\n  console.log(m.has.call(undefined as any, \"a\"));\n\
         } catch (e) {\n  console.log(\"caught\");\n}\n",
        "class M extends Map<string, number> {}\nconst m = new M([[\"a\", 1]]);\n\
         console.log(m.get.call(null as any, \"a\"));\n",
        "const c = new AbortController();\nc.abort.call(null as any);\n",
        "const d = new Date(0);\nconsole.log(d.getTime.call(undefined as any));\n",
    ];
    for src in refused {
        let out = same_both_ways(dir.path(), &["check"], src);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{src}");
        assert!(
            said.contains("a method read as a value keeps the object it was read from"),
            "{src}\n{said}"
        );
    }
    let no_this =
        "const e = new TextEncoder();\nconsole.log(e.encode.call(undefined as any, \"a\"));\n";
    assert!(same_both_ways(dir.path(), &["check"], no_this)
        .status
        .success());
}

/// A stored join of async functions of std that await: compiled as in a whole-program build, not as
/// the join of functions that run to their end when called (velt_sema `body/stored_all.rs`).
#[test]
fn a_std_function_that_awaits_is_told_without_its_body() {
    let dir = with_unit();
    let src = "import { delay } from \"velt/time\";\n\
               async function both(): Promise<number> {\n  \
               const all = [delay(1), delay(2)];\n  await Promise.all(all);\n  return 1;\n}\n\
               console.log(await both());\n";
    for by_units in [false, true] {
        let out = velt(dir.path(), &["build", "--emit", "vir"], src, by_units);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{said}");
        assert_eq!(
            said.contains("std's unit loaded from disk"),
            by_units,
            "{said}"
        );
        let vir = String::from_utf8_lossy(&out.stdout).into_owned();
        let start = |l: &&str| l.starts_with("fn#") && l.contains("_V4both$poll(");
        let from = vir.lines().position(|l| start(&l)).expect("the function");
        let lines: Vec<&str> = (vir.lines().skip(from)).take_while(|l| *l != "}").collect();
        let code = lines.join("\n");
        // The join at run time, of the array; the inline one polls each child itself.
        assert!(code.contains("schedAll("), "by units: {by_units}\n{code}");
        assert!(
            !code.contains("delay$poll("),
            "by units: {by_units}\n{code}"
        );
    }
}
