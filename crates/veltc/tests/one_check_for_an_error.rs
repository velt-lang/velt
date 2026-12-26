//! A mistake in the program's own code costs one check, also where the program has generated code
//! that its last build offers: the errors its bodies have don't depend on that code
//! (`velt_sema::Checked::Refused`). What is said is what a check without any offer says.

use std::path::Path;
use std::process::Output;

/// A program with generated code: `JSON.stringify` of a class.
const PROGRAM: &str = r#"class User {
  constructor(public name: string, public age: number) {}
  greet(): string {
    return `hello ${this.name}`;
  }
}
const users = [new User("Ada", 36)];
console.log(JSON.stringify(users), users[0].greet());
"#;

/// Each with what is added to the program, and how many checks it takes.
const EDITS: &[(&str, &str, usize)] = &[
    ("a type", "const n: number = \"text\";\nconsole.log(n);\n", 1),
    ("a name", "console.log(nothing);\n", 1),
    ("a member", "console.log(users[0].surname);\n", 1),
    ("arguments", "users[0].greet(1, 2);\n", 1),
    ("a type written twice", "function f(u: User): number {\n  return u.name;\n}\nconst s: string = 5;\nconsole.log(f(users[0]), s);\n", 1),
    // The generated code is stale besides: the class has another field.
    ("a field", "class Pet {\n  constructor(public owner: User) {}\n}\nconst p: Pet = 1;\nconsole.log(JSON.stringify([new Pet(users[0])]), p);\n", 1),
    // Errors of a later pass may come from the offered code: checked from scratch.
    ("what is thrown", "function g(): number throws never {\n  throw new Error(\"x\");\n}\nconsole.log(g());\n", 2),
    ("both", "function g(): number throws never {\n  throw new Error(\"x\");\n}\nconst t: string = 1;\nconsole.log(g(), t);\n", 2),
];

fn velt(dir: &Path, cache: &str, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join(cache))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_SEMA_TIMINGS", "1")
        .output()
        .expect("run velt")
}

/// What `o` says without the timings, and how many checks it made.
fn said(o: &Output) -> (String, usize) {
    let err = String::from_utf8_lossy(&o.stderr);
    let (timings, rest): (Vec<&str>, Vec<&str>) =
        err.lines().partition(|l| l.starts_with("velt-sema"));
    let checks = (timings.iter())
        .filter(|l| l.trim_end() == "velt-sema: totals")
        .count();
    let out = String::from_utf8_lossy(&o.stdout);
    (
        format!("{:?}\n{out}\n{}", o.status.code(), rest.join("\n")),
        checks,
    )
}

#[test]
fn an_error_in_the_program_is_told_by_the_first_check() {
    let dir = tempfile::tempdir().expect("temp dir");
    let dir = dir.path();
    let file = dir.join("main.velt");
    for args in [
        &["check", "main.velt"][..],
        &["check", "--json", "main.velt"],
        &["build", "main.velt", "-o", "out"],
    ] {
        std::fs::write(&file, PROGRAM).expect("write");
        let right = velt(dir, "cache", args);
        assert!(right.status.success(), "{args:?}: {}", said(&right).0);
        for (what, edit, checks) in EDITS {
            std::fs::write(&file, format!("{PROGRAM}{edit}")).expect("write");
            let (with, made) = said(&velt(dir, "cache", args));
            assert!(with.starts_with("Some(1)"), "{args:?}, {what}: {with}");
            // With a cache that offers nothing.
            let none = format!("none-{}-{}", args.len(), what.replace(' ', "-"));
            let (without, _) = said(&velt(dir, &none, args));
            assert_eq!(with, without, "{args:?}, {what}");
            assert_eq!(made, *checks, "{args:?}, {what}: checks made");
        }
        // The offer is still there, for the program as it was.
        std::fs::write(&file, PROGRAM).expect("write");
        let (_, made) = said(&velt(dir, "cache", args));
        assert_eq!(made, 1, "{args:?}: put right again");
    }
}

/// Generated code that is rewritten first (it names `globalThis`) is a module of the program while its
/// bodies are checked, also where nothing asks for it any more: with it there, what the last
/// program's code declares counts, and an error of this one is not found.
#[test]
fn an_error_that_stale_generated_code_hides_is_told() {
    let dir = tempfile::tempdir().expect("temp dir");
    let dir = dir.path();
    std::fs::create_dir(dir.join("lib")).expect("lib");
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).expect("write");
    write(
        "lib/gen.velt",
        r#"import { InstanceRequest, Output } from "velt/generate";

export function mark(req: InstanceRequest, out: Output): void {
  out.line(`(globalThis as { counter?: number }).counter = 5;`);
  out.line(`return "marked";`);
}
"#,
    );
    write(
        "lib/index.velt",
        "export declare generated(\"./gen\") function mark<T>(): string;\n",
    );
    let import = "import { mark } from \"./lib\";\nclass P { x: number = 1; }\n";
    write("main.velt", &format!("{import}console.log(mark<P>());\n"));
    let args = &["check", "main.velt"];
    let right = velt(dir, "cache", args);
    assert!(right.status.success(), "{}", said(&right).0);

    let wrong = "console.log(globalThis.counter);\nconst s: string = 5;\nconsole.log(s);\n";
    write("main.velt", &format!("{import}{wrong}"));
    let (with, made) = said(&velt(dir, "cache", args));
    let (without, _) = said(&velt(dir, "none", args));
    let hidden = "`globalThis.counter` has no type";
    assert!(without.contains(hidden), "{without}");
    assert_eq!(with, without);
    assert_eq!(made, 2, "checks made");
}
