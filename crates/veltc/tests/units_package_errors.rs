//! What a dependency package's code that the program never calls is refused for, in a check over
//! std's unit from disk: the same as in a whole-program check. What a generator refuses for a type
//! (`JSON.parse<{ a: number | undefined }>`) went through std's functions, which the walk of the
//! program's std code left out where no code it reaches calls them (velt_sema `generated::demand`).
//! So did the default of a field of a class nothing makes, the program's own too.

mod no_window;
mod test_dir;

use std::path::Path;

const APP: &str = r#"import { a } from "lib";

async function tick(): Promise<void> {
  await null;
}
await tick();
console.log(a());
"#;

/// The rest of the package's module, beside `a`, which the program calls, and what its error says
/// (none: it is right).
const UNCALLED: &[(&str, Option<&str>)] = &[
    (
        "export function j() {\n  return JSON.parse<{ a: number | undefined }>(\"{}\");\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "export function j(a: string | undefined) {\n  console.log(JSON.stringify(a));\n}",
        Some("`JSON.stringify` of a value that may be `undefined`"),
    ),
    (
        "export class K {\n  m() {\n    return () => JSON.parse(\"{}\") as { a: number | undefined };\n  }\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "function g<T>(s: string): T {\n  return JSON.parse<T>(s);\n}\nexport function j() {\n  return g<{ a: number | undefined }>(\"{}\");\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "export async function j(r: Response) {\n  return await r.json<{ a: number | undefined }>();\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "export class K {\n  v = JSON.parse<{ a: number | undefined }>(\"{}\");\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "export class K<T> {\n  t: T | null = null;\n  v = JSON.parse<{ a: number | undefined }>(\"{}\");\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "export class K {\n  v = () => JSON.parse<{ a: number | undefined }>(\"{}\");\n}",
        Some("`JSON.parse` into a type that may hold `undefined`"),
    ),
    (
        "export function j(s: string) {\n  return JSON.stringify(JSON.parse<{ a: number; b: string[] }>(s));\n}",
        None,
    ),
];

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `velt <command> main.velt` of the program in `dir`: what it says but for the units' lines, whether it
/// succeeded, and whether std's unit came from disk.
fn run(dir: &Path, command: &str, units: &str) -> (String, bool, bool) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args([command, "main.velt"])
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", units)
        .env("VELT_UNITS_DISK", dir.join("units"))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let loaded = said.contains("std's unit loaded from disk");
    let text: Vec<&str> = (said.lines())
        .filter(|l| !l.starts_with("velt-units:"))
        .collect();
    let printed = String::from_utf8_lossy(&out.stdout);
    (
        format!("{printed}{}", text.join("\n")),
        out.status.success(),
        loaded,
    )
}

#[test]
fn an_uncalled_function_of_a_package_is_refused_as_in_a_whole_check() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    put(&dir.join("lib/package.velt"), &manifest("name: \"lib\""));
    let depends = "name: \"app\", dependencies: { lib: { path: \"../lib\" } }";
    put(&dir.join("app/package.velt"), &manifest(depends));
    put(&dir.join("app/main.velt"), APP);
    let lib = dir.join("lib/src/lib.velt");
    let write = |rest: &str| {
        put(
            &lib,
            &format!("export function a(): number {{\n  return 1;\n}}\n{rest}\n"),
        )
    };
    // Makes std's unit.
    write("");
    assert!(run(dir, "check", "2").1);
    // The package's, and the classes the program's own too.
    let mut programs: Vec<(&str, bool, Option<&str>)> = vec![];
    for (rest, why) in UNCALLED {
        programs.push((rest, false, *why));
        if rest.starts_with("export class") {
            programs.push((rest, true, *why));
        }
    }
    for (rest, own, why) in programs {
        write(if own { "" } else { rest });
        let app = format!("{APP}{}\n", if own { rest } else { "" });
        put(&dir.join("app/main.velt"), &app);
        for command in ["check", "run"] {
            let (whole, ok, _) = run(dir, command, "off");
            assert_eq!(ok, why.is_none(), "{rest}\n{whole}");
            assert!(whole.contains(why.unwrap_or("")), "{rest}\n{whole}");
            let (units, units_ok, loaded) = run(dir, command, "2");
            assert!(loaded, "{rest}\n{units}");
            assert_eq!((units, units_ok), (whole, ok), "{command}: {rest}");
        }
    }
}
