//! The walk that finds which of std's code a program has goes on from the last one's end when a
//! pass asks again (velt_sema `lazy_std/live_units.rs`). It ends where a walk from the roots does,
//! which `VELT_UNITS_WALK_CHECK` compares: a difference stops the compiler.

mod no_window;
mod test_dir;

/// `velt <command> main.velt` in `dir` by units, std's unit kept there, comparing the walks.
fn velt(dir: &std::path::Path, command: &str) -> std::process::Command {
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    velt.args([command, "main.velt"])
        .current_dir(dir)
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_WALK_CHECK", "1")
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_UNITS_FREEZE")
        .env_remove("VELT_STD_SUMMARY_EAGER");
    velt
}

/// A member read of an `any` has a pass ask again after the program's types are erased
/// (velt_sema `readonly::erase`), which leaves std's `ErrorOptions` the object type
/// `{ cause?: unknown }`: the walk that went on didn't have that one.
const READS_ANY: &str = "const x: any = { a: 1 };\nconsole.log(x.a);\n";

/// As [`READS_ANY`], with read-only types of the program's own among those erased.
const READONLY: &str = r#"interface Point {
  readonly at: readonly number[];
  readonly next?: Readonly<{ name: string }>;
}
const p: Point = { at: [1, 2], next: { name: "n" } };
const held: any = p;
try {
  throw new Error("e", { cause: held.next });
} catch (e) {
  console.log(held.at.length, (e as any).cause.name);
}
"#;

/// Programs whose check, which nothing lowers, asks again after something changed: a method is made
/// for a class that is live already (`Error`'s text), and bodies of std's are checked for the
/// program, one of them on the way to what another throws (`JSON.stringify` of an `unknown`).
const CHECKED: &[&str] = &[
    "console.log(String(new Error(\"x\")));\n",
    "console.log(JSON.stringify({ a: 1 }));\n",
    "function f(x: unknown): string { return JSON.stringify(x); }\nconsole.log(f(1));\n",
    "async function f(x: unknown): Promise<string> { return String(x) + JSON.stringify(x); }\n\
     console.log(await f(1));\n",
];

#[test]
fn a_check_s_walk_that_goes_on_ends_where_one_from_the_roots_does() {
    let dir = test_dir::TestDir::new();
    for src in CHECKED {
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = velt(dir.path(), "check").output().unwrap();
        let err = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{src}\n{err}");
    }
}

#[test]
fn a_walk_that_goes_on_ends_where_one_from_the_roots_does() {
    let dir = test_dir::TestDir::new();
    for (src, want) in [(READS_ANY, "1\n"), (READONLY, "2 n\n")] {
        std::fs::write(dir.path().join("main.velt"), src).unwrap();
        let ran = velt(dir.path(), "run").output().unwrap();
        let err = String::from_utf8_lossy(&ran.stderr);
        assert!(ran.status.success(), "{src}\n{err}");
        let out = String::from_utf8_lossy(&ran.stdout).replace('\r', "");
        assert_eq!(out, want, "{src}\n{err}");
    }
}
