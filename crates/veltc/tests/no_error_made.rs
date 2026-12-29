//! A program none of whose live code makes an `Error`, though a function type says that a call may
//! throw one: a package's function takes a callback, and another, which nothing calls, throws. A debug
//! build that links std's prebuilt objects (the executor's, the output's) has none of their code
//! either, so std's header of an uncaught error isn't checked (velt_vir lower/entry.rs
//! `makes_errors`). And the other way: an error made anywhere is reported whole.

use std::path::Path;
use std::process::Output;

mod no_window;
mod test_dir;

const LIB: &str = r#"import { CallbackContext, NativeCallback } from "velt/ffi";

export type Each = (i: i32, ctx: CallbackContext) => void;

export function queued(f: (i: i32) => void): NativeCallback<Each> {
  return new NativeCallback<Each>(f);
}

export function apply(f: (n: number) => number, n: number): number {
  return f(n);
}

/** Nothing calls it. */
export function never(): number {
  return apply((n) => {
    throw new Error(`never ${n}`);
  }, 1);
}

/** Nor this. */
export function neverQueued(): NativeCallback<Each> {
  return queued((i) => {
    throw new Error(`never ${i}`);
  });
}

export class Refused extends Error {}

export function strict(n: number): number {
  if (n > 0) {
    throw new Refused(`no ${n}`);
  }
  return n;
}
"#;

/// Programs that make no error, and what each prints.
const NONE: &[(&str, &str)] = &[
    (
        "import { queued } from \"q\";\n\nfunction main() {\n  using cb = queued((i) => {\n    \
         console.log(`call ${i}`);\n  });\n  console.log(\"end\");\n}\n",
        "end\n",
    ),
    (
        "import { apply } from \"q\";\n\nfunction main() {\n  console.log(apply((n) => n + 1, 1));\n}\n",
        "2\n",
    ),
    (
        "import { apply } from \"q\";\n\nasync function main(): Promise<void> {\n  await sleep(1);\n  \
         console.log(apply((n) => n + 1, 1));\n}\n",
        "2\n",
    ),
    (
        "import { apply } from \"q\";\n\nconst t = spawn(async (): Promise<number> => apply((n) => n + 1, 1));\n\
         console.log(await t);\n",
        "2\n",
    ),
    (
        "import { apply } from \"q\";\n\nsetTimeout(() => console.log(apply((n) => n + 1, 1)), 1);\n",
        "2\n",
    ),
];

/// What a callback does that throws, and the report: errors of the package, of std, of the program,
/// of a call of the system and of lowering itself.
const MADE: &[(&str, &str)] = &[
    ("strict(n)", "Uncaught Refused [Error]: no 1"),
    (
        "(JSON.parse(\"[1\") as number[]).length",
        "Uncaught SyntaxError: Expected ',' or ']' after array element",
    ),
    (
        "decodeURIComponent(\"%\").length",
        "Uncaught URIError: URI malformed",
    ),
    ("own(n)", "Uncaught Own: own 1"),
    (
        "readFileSync(\"no/such/file\").length",
        "Uncaught IoError: ENOENT: no such file or directory",
    ),
    (
        "(\"s\" as any) as number",
        "Uncaught TypeError: the value is not a number (it is a string)",
    ),
    (
        "`${[Symbol(\"s\")]}`.length",
        "Uncaught TypeError: Cannot convert a Symbol value to a string",
    ),
];

fn project(dir: &Path) {
    let write = |at: &str, text: &str| {
        let at = dir.join(at);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    let import = "import type { Package } from \"velt/package\";\n\n";
    write(
        "q/package.velt",
        &format!("{import}export const pkg: Package = {{ name: \"q\", version: \"0.1.0\" }};\n"),
    );
    write("q/src/lib.velt", LIB);
    write(
        "app/package.velt",
        &format!(
            "{import}export const pkg: Package = {{\n  name: \"app\",\n  version: \"0.1.0\",\n  \
             dependencies: {{ q: {{ path: \"../q\" }} }},\n}};\n"
        ),
    );
}

/// `velt <args> src/main.velt` for the program `src`, over the build cache of `dir`, with `env`.
fn velt(dir: &Path, src: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(app.join("src/main.velt"), src).unwrap();
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg("src/main.velt")
        .current_dir(app)
        .env("NO_COLOR", "1")
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_DEBUG_ALLOC", "1")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env_remove("VELT_PREBUILT_HOOKS")
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

/// What `velt` is run with, its variables, and whether it is seen to link prebuilt objects.
type Build<'a> = (&'static [&'static str], Vec<(&'static str, &'a str)>, bool);

/// The builds each program is run by, each with whether it is seen to link prebuilt objects: a debug
/// build, which has those the first run left in the cache, one by std's unit, and a release build.
fn builds(disk: &str) -> [Build<'_>; 3] {
    let units = vec![
        ("VELT_UNITS", "2"),
        ("VELT_UNITS_DISK", disk),
        ("VELT_UNITS_MAKE", "1"),
    ];
    [
        (&["run"], vec![], true),
        (&["run"], units, false),
        (&["run", "--release"], vec![], false),
    ]
}

/// What a build says that links prebuilt objects (`VELT_STD_OBJECT_STATS`).
const LINKED: &str = "objects linked";

#[test]
fn a_program_that_makes_no_error_needs_no_header_for_one() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    project(dir);
    let disk = dir.join("units").to_string_lossy().into_owned();
    velt(dir, NONE[0].0, &["run"], &[("VELT_PREBUILT_HOOKS", "fill")]);
    for (src, out) in NONE {
        for (args, env, object) in builds(&disk) {
            let o = velt(dir, src, args, &env);
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(o.status.success(), "{args:?} {env:?}: {src}{err}");
            assert_eq!(
                String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
                *out
            );
            // Without them std's code of the same is in the program, and makes errors.
            assert!(!object || err.contains(LINKED), "{args:?} {env:?}: {err}");
            assert!(!err.contains("debug-alloc:"), "{args:?} {env:?}: {err}");
        }
    }
}

#[test]
fn an_error_made_anywhere_is_reported_whole() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    project(dir);
    let disk = dir.join("units").to_string_lossy().into_owned();
    velt(dir, NONE[0].0, &["run"], &[("VELT_PREBUILT_HOOKS", "fill")]);
    for (throws, report) in MADE {
        let mut src = String::from("import { apply } from \"q\";\n");
        if throws.contains("strict") {
            src = src.replace("apply", "apply, strict");
        }
        if throws.contains("readFileSync") {
            src.push_str("import { readFileSync } from \"velt/fs\";\n");
        }
        if throws.contains("own") {
            src.push_str(
                "\nclass Own extends Error {\n  name = \"Own\";\n}\n\nfunction own(n: number): number {\n  \
                 throw new Own(`own ${n}`);\n}\n",
            );
        }
        src.push_str(&format!(
            "\nfunction main() {{\n  console.log(\"start\");\n  console.log(apply((n) => {throws}, 1));\n}}\n"
        ));
        for (args, env, object) in builds(&disk) {
            let o = velt(dir, &src, args, &env);
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!(o.status.code(), Some(1), "{args:?} {env:?}: {src}{err}");
            assert_eq!(String::from_utf8_lossy(&o.stdout).trim_end(), "start");
            assert!(err.contains(report), "{args:?} {env:?}: {src}{err}");
            assert!(!object || err.contains(LINKED), "{args:?} {env:?}: {err}");
        }
    }
}
