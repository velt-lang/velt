//! A debug build, and every build with `VELT_UNITS=auto`: a program with `async` code outside std
//! starts from std's checked unit where one is on disk, one without is built as without the unit,
//! however much of std it uses (#5249). Whichever build runs, the program does the same, and
//! nothing is said about units. A release build and a check take the unit only when asked to, and
//! nothing does with `VELT_UNITS=off`.

mod no_window;
mod test_dir;

use std::path::Path;

fn velt(args: &[&str], dir: &Path, disk: &Path) -> std::process::Command {
    let mut cmd = no_window::command(Path::new(env!("CARGO_BIN_EXE_velt")));
    cmd.args(args)
        .current_dir(dir)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_UNITS_DISK", disk)
        .env("VELT_BUILD_CACHE", "off");
    for v in [
        "VELT_UNITS",
        "VELT_UNITS_MAKE",
        "VELT_UNITS_SAY",
        "VELT_STD_SUMMARY_EAGER",
    ] {
        cmd.env_remove(v);
    }
    cmd
}

/// Does `velt run` of `src` start from std's unit in `disk`, by default and with
/// `VELT_UNITS=auto` alike? After comparing both with a run without the unit, which must print
/// `prints`.
fn served(src: &str, prints: &str, disk: &Path) -> bool {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let run = |env: &[(&str, &str)]| {
        let mut cmd = velt(&["run", "main.velt"], dir.path(), disk);
        let out = cmd.envs(env.iter().copied()).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let whole = run(&[("VELT_UNITS", "off")]);
    assert_eq!(
        (whole.0, whole.1.trim_end()),
        (Some(0), prints),
        "{whole:?}"
    );
    let served = |env: &[(&str, &str)]| {
        assert_eq!(whole, run(env), "{src}");
        let (_, _, said) = run(&[env, &[("VELT_UNITS_SAY", "1")]].concat());
        let refused = said.contains("can't serve") || said.contains("whole-program");
        assert!(!refused, "{src}: {said}");
        said.contains(LOADED)
    };
    let by_default = served(&[]);
    assert_eq!(by_default, served(&[("VELT_UNITS", "auto")]), "{src}");
    by_default
}

/// What a build or check that starts from std's unit says with `VELT_UNITS_SAY`.
const LOADED: &str = "std's unit loaded from disk";

/// Programs without `async` code, small and with much of std.
const PLAIN: &[(&str, &str)] = &[
    ("console.log(\"hi\");\n", "hi"),
    (
        r#"import { join } from "velt/path";
import { readFileSync, existsSync } from "velt/fs";
const m = new Map<string, number>([["a", 1]]);
const text = existsSync("main.velt") ? readFileSync(join(".", "main.velt")) : "";
console.log(m.size, text.length > 0, JSON.stringify({ a: [1, 2] }), "a-b".replace(/-/g, "+"));
"#,
        "1 true {\"a\":[1,2]} a+b",
    ),
];

/// Every form that makes a program's own code `async`.
const TASKS: &[(&str, &str)] = &[
    (
        "async function f(): Promise<number> {\n  return 1;\n}\nf().then((n) => console.log(n));\n",
        "1",
    ),
    (
        "const f = async (n: number): Promise<number> => n;\nf(2).then((n) => console.log(n));\n",
        "2",
    ),
    (
        "class A {\n  async f(): Promise<number> {\n    return 3;\n  }\n}\nnew A().f().then((n) => console.log(n));\n",
        "3",
    ),
    ("await sleep(1);\nconsole.log(4);\n", "4"),
];

#[test]
fn a_build_starts_from_stds_unit_where_the_program_has_async_code_and_only_there() {
    let tmp = test_dir::TestDir::new();
    let disk = tmp.path().join("units");
    // No unit on disk: the build is the whole program's.
    assert!(!served(TASKS[0].0, TASKS[0].1, &disk));

    let made = velt(&["cache", "warm"], tmp.path(), &disk)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    for (src, prints) in TASKS {
        assert!(served(src, prints, &disk), "without the unit: {src}");
    }
    for (src, prints) in PLAIN {
        assert!(!served(src, prints, &disk), "from the unit: {src}");
    }

    // What takes the unit only when asked to.
    let main = tmp.path().join("main.velt");
    std::fs::write(&main, TASKS[0].0).unwrap();
    let loads = |args: &[&str], units: Option<&str>| {
        let mut cmd = velt(args, tmp.path(), &disk);
        cmd.envs(units.map(|u| ("VELT_UNITS", u)));
        let out = cmd.env("VELT_UNITS_SAY", "1").output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {said}");
        said.contains(LOADED)
    };
    let release = ["build", "--release", "main.velt", "-o", "main"];
    let vir = ["build", "--emit=vir", "main.velt"];
    for args in [&release[..], &vir, &["check", "main.velt"]] {
        assert!(!loads(args, None), "{args:?}");
        assert!(loads(args, Some("auto")), "{args:?}");
    }
    let debug = ["build", "main.velt", "-o", "main"];
    assert!(loads(&debug, None));
    assert!(!loads(&debug, Some("off")));
}
