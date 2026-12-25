//! The compiler's commands in a package: `build`, `run`, `check`, `test`, `fmt` and `manifest` find
//! it around the current directory, read its manifest and take its modules. Its dependencies are
//! directories, which the compiler opens without `velt` (`vpm::local`).

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;

struct Sandbox {
    _tmp: test_dir::TestDir,
    dir: PathBuf,
}

fn sandbox() -> Sandbox {
    // `velt build` / `run` / `test` link programs against the runtime libraries.
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path().to_path_buf();
    Sandbox { _tmp: tmp, dir }
}

impl Sandbox {
    fn velt(&self, cwd: &str, args: &[&str]) -> Output {
        self.velt_with(cwd, args, &[])
    }

    fn velt_with(&self, cwd: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
        let cwd = self.dir.join(cwd);
        let mut command = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        command
            .args(args)
            .current_dir(&cwd)
            .env("VELT_HOME", self.dir.join("home"))
            .env("VELT_REGISTRY", self.dir.join("home").join("registry"))
            .env_remove("VELT_LAUNCHER")
            .env_remove("VELT_CLI")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("NO_COLOR");
        for (name, value) in env {
            command.env(name, value);
        }
        command.output().unwrap()
    }

    /// Run and assert success; returns stderr (status lines).
    fn ok(&self, cwd: &str, args: &[&str]) -> String {
        let o = self.velt(cwd, args);
        let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(
            o.status.success(),
            "`velt {}` failed:\n{stderr}{}",
            args.join(" "),
            String::from_utf8_lossy(&o.stdout)
        );
        stderr
    }

    fn fail(&self, cwd: &str, args: &[&str]) -> String {
        let o = self.velt(cwd, args);
        assert!(!o.status.success(), "`velt {}` should fail", args.join(" "));
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// A package `name` in `parent` as `velt new` makes it (`template`: `app` or `lib`).
    fn new_package(&self, parent: &str, name: &str, template: &str) {
        let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../share/velt/templates");
        let root = self.dir.join(parent).join(name);
        for dir in ["src", "tests"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            for entry in std::fs::read_dir(templates.join(template).join(dir)).unwrap() {
                let file = entry.unwrap().path();
                std::fs::copy(&file, root.join(dir).join(file.file_name().unwrap())).unwrap();
            }
        }
        let minor = env!("CARGO_PKG_VERSION").rsplit_once('.').unwrap().0;
        let manifest = format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", velt: \"{minor}\" }};\n"
        );
        std::fs::write(root.join("package.velt"), manifest).unwrap();
    }

    /// Makes `dependency`, beside it, a dependency of the package `name`.
    fn depend(&self, name: &str, dependency: &str) {
        let manifest = self.read(&format!("{name}/package.velt")).replacen(
            " };",
            &format!(", dependencies: {{ {dependency}: {{ path: \"../{dependency}\" }} }} }};"),
            1,
        );
        self.write(&format!("{name}/package.velt"), &manifest);
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(rel)).unwrap()
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.dir.join(rel), text).unwrap();
    }
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn check_in_a_library_package_checks_src_lib() {
    let s = sandbox();
    s.new_package("", "util", "lib");
    let o = s.velt("util", &["check"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    s.write(
        "util/src/lib.velt",
        "export function f(): i64 {\n  return \"x\";\n}\n",
    );
    let err = s.fail("util", &["check"]);
    assert!(err.contains("lib.velt:2:"), "{err}");
    std::fs::remove_file(s.dir.join("util/src/lib.velt")).unwrap();
    let err = s.fail("util", &["check"]);
    assert!(
        err.contains("has neither `src/main.velt` nor `src/lib.velt`"),
        "{err}"
    );
    // A configured entry that is missing is an error, even when `src/lib.velt` exists.
    s.write(
        "util/src/lib.velt",
        "export function f(): i64 {\n  return 1;\n}\n",
    );
    let manifest = std::fs::read_to_string(s.dir.join("util/package.velt")).unwrap();
    let manifest = manifest.replacen(
        "version: \"0.1.0\"",
        "version: \"0.1.0\", entry: \"src/app.velt\"",
        1,
    );
    s.write("util/package.velt", &manifest);
    let err = s.fail("util", &["check"]);
    assert!(err.contains("has no `src/app.velt` to check"), "{err}");
}

/// `fn(): i64` returning a string: one type error at line 2 of the file.
const BAD: &str = "export function bad(): i64 {\n  return \"x\";\n}\n";

#[test]
fn check_in_a_package_checks_every_module_under_src_and_tests() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.ok("app", &["check"]);
    // Nothing imports these, so only checking the whole package finds their errors.
    std::fs::create_dir_all(s.dir.join("app/src/util")).unwrap();
    s.write("app/src/lib.velt", BAD);
    s.write("app/src/util/unused.velt", BAD);
    s.write("app/tests/lib.test.velt", BAD);
    let err = s.fail("app", &["check"]);
    for file in ["lib.velt:2:", "unused.velt:2:", "lib.test.velt:2:"] {
        assert!(err.contains(file), "missing `{file}` in:\n{err}");
    }
    let out = s.velt("app", &["check", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["errors"], 3, "{json}");
    // `velt check <file>` still checks only that file and its imports.
    s.ok("app", &["check", "src/main.velt"]);

    // A module both the entry and the library import is checked, and reported, once.
    for file in [
        "src/lib.velt",
        "src/util/unused.velt",
        "tests/lib.test.velt",
    ] {
        std::fs::remove_file(s.dir.join("app").join(file)).unwrap();
    }
    s.write("app/src/shared.velt", BAD);
    s.write("app/src/lib.velt", "import { bad } from \"./shared\";\n");
    let main = s.read("app/src/main.velt");
    s.write(
        "app/src/main.velt",
        &format!("import {{ bad }} from \"./shared\";\n{main}"),
    );
    let err = s.fail("app", &["check"]);
    assert_eq!(err.matches("shared.velt:2:").count(), 1, "{err}");
}

#[test]
fn check_validates_the_entry_main_but_not_other_modules() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.write("app/src/helper.velt", "export const main: i64 = 1;\n");
    s.ok("app", &["check"]);
    s.write("app/src/main.velt", "export function f() {}\n");
    let err = s.fail("app", &["check"]);
    assert!(err.contains("`main` function not found"), "{err}");
}

#[test]
fn check_accepts_an_unimported_main_next_to_a_custom_entry() {
    let s = sandbox();
    s.new_package("", "app", "app");
    let manifest = s.read("app/package.velt").replacen(
        "version: \"0.1.0\"",
        "version: \"0.1.0\", entry: \"src/app.velt\"",
        1,
    );
    s.write("app/package.velt", &manifest);
    s.write("app/src/app.velt", "function main() {}\n");
    // `src/main.velt` (from `velt new`) and `src/main/index.velt` would both be module `main`.
    std::fs::create_dir_all(s.dir.join("app/src/main")).unwrap();
    s.write("app/src/main/index.velt", "export function f() {}\n");
    s.ok("app", &["build"]);
    s.ok("app", &["check"]);
    s.write("app/src/main.velt", BAD);
    let err = s.fail("app", &["check"]);
    let at = format!("{}:2:", Path::new("src").join("main.velt").display());
    assert!(err.contains(&at), "missing `{at}` in:\n{err}");
}

#[test]
fn check_accepts_a_module_named_like_a_dependency() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.new_package("", "util", "lib");
    s.write(
        "util/src/lib.velt",
        "export function u(): i64 {\n  return 1;\n}\n",
    );
    s.depend("app", "util");
    s.write("app/src/util.velt", "export function local() {}\n");
    s.write(
        "app/tests/u.test.velt",
        "import { u } from \"util\";\nexport function test_u() {\n  assertEq(u(), 1);\n}\n",
    );
    s.write(
        "app/src/main.velt",
        "import { u } from \"util\";\nfunction main() {\n  console.log(`${u()}`);\n}\n",
    );
    s.ok("app", &["build"]);
    s.ok("app", &["check"]);
    // Without the entry importing it, `src/util.velt` is loaded before the test's `util`.
    s.write("app/src/main.velt", "function main() {}\n");
    s.ok("app", &["check"]);
    s.ok("app", &["test"]);
}

#[test]
fn check_checks_modules_under_a_std_directory() {
    let s = sandbox();
    s.new_package("", "app", "app");
    std::fs::create_dir_all(s.dir.join("app/src/std")).unwrap();
    s.write("app/src/std/x.velt", "export function x() {}\n");
    s.ok("app", &["build"]);
    s.ok("app", &["check"]);
    s.write("app/src/std/x.velt", BAD);
    let err = s.fail("app", &["check"]);
    let at = format!("{}:2:", Path::new("std").join("x.velt").display());
    assert!(err.contains(&at), "missing `{at}` in:\n{err}");
}

#[test]
fn check_and_test_leave_nested_packages_alone() {
    let s = sandbox();
    s.new_package("", "app", "app");
    // A package inside `src/`: its manifest is not a module, and its files are its own.
    s.new_package("app/src", "vendored", "lib");
    s.write("app/src/vendored/src/lib.velt", BAD);
    s.write(
        "app/src/vendored/src/lib.test.velt",
        "export function test_fails() {\n  assertEq(1, 2);\n}\n",
    );
    s.ok("app", &["check"]);
    let out = s.ok("app", &["test"]);
    assert!(!out.contains("test_fails"), "{out}");
    // In the nested package, its files are checked.
    s.fail("app/src/vendored", &["check"]);
}

#[cfg(unix)]
#[test]
fn check_does_not_follow_symlinked_directories() {
    let s = sandbox();
    s.new_package("", "app", "app");
    std::os::unix::fs::symlink("..", s.dir.join("app/src/up")).unwrap();
    s.write("app/examples.velt", BAD);
    s.ok("app", &["check"]);
}

#[test]
fn a_missing_custom_entry_is_named_without_calling_the_package_a_library() {
    let s = sandbox();
    s.new_package("", "util", "lib");
    let manifest = s.read("util/package.velt").replacen(
        "version: \"0.1.0\"",
        "version: \"0.1.0\", entry: \"src/app.velt\"",
        1,
    );
    s.write("util/package.velt", &manifest);
    let err = s.fail("util", &["build"]);
    assert!(err.contains("has no `src/app.velt` to build"), "{err}");
    assert!(!err.contains("library"), "{err}");
    let err = s.fail("util", &["check"]);
    assert!(err.contains("has no `src/app.velt` to check"), "{err}");
    assert!(!err.contains("library"), "{err}");
}

#[test]
fn import_of_undeclared_package_is_reported() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.write(
        "app/src/main.velt",
        "import { f } from \"json\";\nfunction main() {}\n",
    );
    let err = s.fail("app", &["build"]);
    assert!(
        err.contains("package `json` is not a dependency, and no npm package of that name was found (add it with `velt add json`"),
        "{err}"
    );
}

#[test]
fn a_package_builds_and_runs() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.ok("app", &["build"]);
    let exe = if cfg!(windows) {
        "app/target/velt/app.exe"
    } else {
        "app/target/velt/app"
    };
    assert!(s.dir.join(exe).is_file());
    let o = s.velt("app", &["run"]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "Hello, world!\n");
}

/// Needs the full compiler pipeline and the prelude's `assert`.
#[test]
fn test_runner_reports_passes_and_failures() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.write(
        "app/src/math.test.velt",
        "export function test_ok() { assert(1 + 1 == 2); }\n\
         export function test_bad() { assertEq(1, 2); }\n\
         export function test_after() { console.log(\"still runs\"); }\n",
    );
    let o = s.velt("app", &["test"]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(1), "{stdout}");
    for want in [
        "ok test_ok",
        "FAILED test_bad",
        "still runs",
        "ok test_after",
        "4 passed; 1 failed", // + the template's two tests in tests/greet.test.velt
    ] {
        assert!(stdout.contains(want), "missing `{want}` in:\n{stdout}");
    }
    assert!(Path::new(&s.dir.join("app/target/velt/test")).is_dir());
}

/// `--filter` runs the matching tests; `--no-run --json` builds their harness without running
/// it and names it, for a debugger ("Debug test" in VS Code).
#[test]
fn test_filter_and_no_run() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.write(
        "app/src/math.test.velt",
        "export function test_add() { console.log(\"add ran\"); }\n\
         export function test_add_more() { assert(1 + 1 == 2); }\n\
         export function test_bad() { assertEq(1, 2); }\n",
    );
    let o = s.velt("app", &["test", "--filter", "add"]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{stdout}");
    for want in ["ok test_add", "ok test_add_more", "2 passed; 0 failed"] {
        assert!(stdout.contains(want), "missing `{want}` in:\n{stdout}");
    }
    assert!(!stdout.contains("test_bad"), "{stdout}");

    let o = s.velt(
        "app",
        &[
            "test",
            "src/math.test.velt",
            "--filter",
            "test_bad",
            "--no-run",
            "--json",
        ],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(out["errors"], 0, "{out}");
    let harnesses = out["harnesses"].as_array().unwrap();
    assert_eq!(harnesses.len(), 1, "{out}");
    let h = &harnesses[0];
    assert_eq!(h["tests"], serde_json::json!(["test_bad"]), "{out}");
    assert!(
        h["file"].as_str().unwrap().ends_with("math.test.velt"),
        "{out}"
    );
    // Built, not run: run by hand, it runs its tests itself and the assertion fails.
    let exe = Path::new(h["executable"].as_str().unwrap());
    let run = std::process::Command::new(exe).output().unwrap();
    assert_eq!(run.status.code(), Some(1));
    let out = String::from_utf8_lossy(&run.stdout);
    assert!(
        out.contains("FAILED test_bad\n    AssertionError: assertEq failed\n")
            && out.contains("     right: 2 at "),
        "{out}"
    );
    // In a directory of its own, so debugging it doesn't block the next run's link.
    assert_eq!(
        exe.parent().and_then(|d| d.file_name()),
        Some(std::ffi::OsStr::new("debug")),
        "{out}"
    );
    assert!(h["debugInfo"].is_boolean(), "{out}");
    if !cfg!(windows) {
        assert_eq!(h["debugInfo"], true, "{out}");
    }

    // `--exact`: `test_add` alone, not `test_add_more`.
    let o = s.velt(
        "app",
        &[
            "test", "--filter", "test_add", "--exact", "--no-run", "--json",
        ],
    );
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        out["harnesses"][0]["tests"],
        serde_json::json!(["test_add"]),
        "{out}"
    );
    let o = s.velt("app", &["test", "--filter", "test_add", "--exact"]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("1 passed; 0 failed"), "{stdout}");

    // No match: said, and nothing built or run.
    let _ = std::fs::remove_dir_all(s.dir.join("app/target/velt/test"));
    let nope = ["test", "--filter", "nope"];
    let o = s.velt("app", &[&nope[..], &["--pass-with-no-tests"]].concat());
    assert_eq!(o.status.code(), Some(0));
    let o = s.velt("app", &[&nope[..], &["--no-run", "--json"]].concat());
    assert_eq!(o.status.code(), Some(5));
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(out["harnesses"], serde_json::json!([]), "{out}");
    let _ = std::fs::remove_dir_all(s.dir.join("app/target/velt/test"));
    let o = s.velt("app", &nope);
    assert_eq!(o.status.code(), Some(5));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "");
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(stderr.contains("no tests match `nope`"), "{stderr}");
    assert!(!s.dir.join("app/target/velt/test").exists());

    // A test file that does not parse: its errors, with their location, are in the JSON.
    s.write("app/src/garbled.test.velt", "export function test_y( {\n");
    let o = s.velt("app", &["test", "--filter", "test_y", "--no-run", "--json"]);
    assert_eq!(o.status.code(), Some(1));
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(out["errors"].as_u64().unwrap() >= 1, "{out}");
    let located = out["diagnostics"].as_array().unwrap().iter().any(|d| {
        d["location"]["file"]
            .as_str()
            .is_some_and(|f| f.ends_with("garbled.test.velt"))
    });
    assert!(located, "{out}");
    std::fs::remove_file(s.dir.join("app/src/garbled.test.velt")).unwrap();

    // A test that does not build is reported in the JSON.
    s.write(
        "app/src/broken.test.velt",
        "export function test_x() { const n: number = \"no\"; }\n",
    );
    let o = s.velt("app", &["test", "--filter", "test_x", "--no-run", "--json"]);
    assert_eq!(o.status.code(), Some(1));
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(out["errors"].as_u64().unwrap() >= 1, "{out}");
    assert_eq!(out["harnesses"], serde_json::json!([]), "{out}");
}

#[test]
fn manifest_json_prints_the_validated_manifest() {
    let s = sandbox();
    s.new_package("", "app", "app");
    s.new_package("", "util", "lib");
    s.depend("app", "util");
    let out = s.velt("app/src", &["manifest", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["name"], "app");
    assert_eq!(json["entry"], "src/main.velt");
    assert_eq!(json["dependencies"]["util"]["path"], "../util");

    s.write(
        "app/package.velt",
        "export const pkg: Package = { name: \"app\" };\n",
    );
    let err = s.fail("app", &["manifest", "--json"]);
    assert!(
        err.contains("package.velt:1:29: error: the manifest is missing `version`"),
        "{err}"
    );
}

#[test]
fn a_velt_toml_is_reported_with_its_conversion() {
    let s = sandbox();
    s.new_package("", "app", "app");
    std::fs::remove_file(s.dir.join("app/package.velt")).unwrap();
    s.write(
        "app/velt.toml",
        "[package]\nname = \"app\"\nversion = \"0.2.0\"\n\n[paths]\n\"@app/*\" = \"src/*\"\n",
    );
    let err = s.fail("app", &["build"]);
    assert!(
        err.contains("is no longer read; the manifest is `package.velt`"),
        "{err}"
    );
    let converted = &err[err.find("import type").expect("the converted manifest")..];
    assert!(converted.contains("\"@app/*\": \"src/*\""), "{converted}");
    // Saving the printed file is all the migration takes.
    s.write("app/package.velt", converted);
    s.ok("app", &["build"]);
}

#[test]
fn manifest_checks_and_every_command_reports_the_same_error() {
    let s = sandbox();
    s.new_package("", "app", "app");
    let checked = s.ok("app/src", &["manifest"]);
    assert!(
        checked.contains("Checked") && checked.contains("(app 0.1.0)"),
        "{checked}"
    );
    s.write(
        "app/package.velt",
        "export const pkg: Package = { name: \"app\", version: \"0.1.0\", deps: {} };\n",
    );
    for args in [&["manifest"][..], &["manifest", "--json"], &["build"]] {
        let err = s.fail("app", args);
        assert!(
            err.contains("package.velt:1:62: error: unknown key `deps` in the manifest"),
            "velt {}: {err}",
            args.join(" ")
        );
    }
}

#[test]
fn fmt_reports_a_velt_toml_like_every_command() {
    let s = sandbox();
    s.new_package("", "app", "app");
    std::fs::remove_file(s.dir.join("app/package.velt")).unwrap();
    s.write(
        "app/velt.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );
    let err = s.fail("app", &["fmt"]);
    assert!(
        err.contains("is no longer read; the manifest is `package.velt`"),
        "{err}"
    );
}

/// `.ts` and `.tsx` modules next to `.velt` ones (#354): imported, run as the root file, tested,
/// checked with the whole package and formatted. Needs the full compiler pipeline.
#[test]
fn ts_and_tsx_modules_in_a_package() {
    let s = sandbox();
    s.new_package("", "app", "app");
    let manifest = s.read("app/package.velt").replacen(
        "{ name: \"app\", ",
        "{\n  name: \"app\",\n  jsx: { importSource: \"./ui\" },\n  ",
        1,
    );
    let manifest = manifest
        .replacen(", velt:", ",\n  velt:", 1)
        .replacen(" };", ",\n};", 1);
    s.write("app/package.velt", &manifest);
    s.write(
        "app/src/model.ts",
        "export function greet(name: string): string {\n  return `Hello, ${name}!`;\n}\n",
    );
    s.write(
        "app/src/card.tsx",
        "export function Card(props: { title: string }): JSX.Element {\n  return <h1>{props.title}</h1>;\n}\n",
    );
    s.write(
        "app/src/main.velt",
        "import { renderToStringSync } from \"velt/jsx\";\nimport { Card } from \"./card\";\nimport { greet } from \"./model\";\n\nfunction main() {\n  console.log(greet(\"ts\"));\n  console.log(renderToStringSync(<Card title=\"tsx\" />));\n}\n",
    );
    // The package's JSX provider applies to `.tsx` modules.
    let err = s.fail("app", &["check"]);
    assert!(
        err.contains("card.tsx:2:10") && err.contains("from `jsx.importSource` in package.velt"),
        "{err}"
    );
    std::fs::create_dir_all(s.dir.join("app/ui")).unwrap();
    s.write(
        "app/ui/jsx-runtime.velt",
        "export * from \"velt/jsx/jsx-runtime\";\n",
    );
    s.ok("app", &["check"]);
    let o = s.velt("app", &["run"]);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "Hello, ts!\n<h1>tsx</h1>\n",
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );

    // A `.ts` root file, and a `.test.ts` test file.
    s.write(
        "app/src/hello.ts",
        "import { greet } from \"./model\";\n\nfunction main() {\n  console.log(greet(\"root\"));\n}\n",
    );
    let o = s.velt("app", &["run", "src/hello.ts"]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "Hello, root!\n");
    s.write(
        "app/tests/model.test.ts",
        "import { greet } from \"../src/model\";\n\nexport function test_greet() {\n  assertEq(greet(\"a\"), \"Hello, a!\");\n}\n",
    );
    // `velt test` runs `model.test.ts` and `model.test.velt` side by side.
    s.write(
        "app/tests/model.test.velt",
        "export function test_velt() {\n  assertEq(1, 1);\n}\n",
    );
    let o = s.velt("app", &["test"]);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success() && stdout.contains("ok test_greet") && stdout.contains("ok test_velt"),
        "{stdout}"
    );
    s.ok("app", &["fmt", "--check"]);
    // Whole-package `velt check` reports files with the same module path, whatever imports them.
    s.write("app/src/dup.velt", "export function d() {}\n");
    s.write("app/src/dup.ts", "export function d() {}\n");
    let err = s.fail("app", &["check"]);
    for msg in [
        "`src/dup.ts` and `src/dup.velt` have the same module path",
        "`tests/model.test.ts` and `tests/model.test.velt` have the same module path",
    ] {
        assert!(err.contains(msg), "missing `{msg}` in:\n{err}");
    }
    let out = s.velt("app", &["check", "--json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["errors"], 2, "{json}");
    for file in ["src/dup.ts", "tests/model.test.velt"] {
        std::fs::remove_file(s.dir.join("app").join(file)).unwrap();
    }
    s.ok("app", &["check"]);

    // Whole-package `velt check` reports a `.ts` module nothing imports.
    s.write("app/src/extra.ts", BAD);
    let err = s.fail("app", &["check"]);
    assert!(err.contains("extra.ts:2:"), "{err}");
}

#[test]
fn a_package_written_in_typescript_needs_no_entry() {
    let s = sandbox();
    s.new_package("", "textkit", "lib");
    std::fs::remove_file(s.dir.join("textkit/src/lib.velt")).unwrap();
    std::fs::remove_dir_all(s.dir.join("textkit/tests")).unwrap();
    s.write("textkit/src/lib.ts", "export { shout } from \"./shout\";\n");
    s.write(
        "textkit/src/shout.ts",
        "export function shout(s: string): string {\n  return `${s}!`;\n}\n",
    );
    s.ok("textkit", &["check"]);
    s.new_package("", "app", "app");
    s.depend("app", "textkit");
    std::fs::remove_file(s.dir.join("app/src/main.velt")).unwrap();
    s.write(
        "app/src/main.ts",
        "import { shout } from \"textkit\";\nimport { shout as again } from \"textkit/shout\";\n\nfunction main() {\n  console.log(again(shout(\"hi\")));\n}\n",
    );
    s.ok("app", &["check"]);
    let o = s.velt("app", &["run"]);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "hi!!\n",
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    // Two default entries are ambiguous, as two candidates of an import are.
    s.write("app/src/main.velt", "function main() {}\n");
    let err = s.fail("app", &["run"]);
    assert!(
        err.contains("more than one `src/main` module: `src/main.velt`, `src/main.ts`"),
        "{err}"
    );
}

#[test]
fn a_pin_this_velt_does_not_satisfy_is_a_warning() {
    // #948: started without the launcher, which selects toolchains, the compiler says when a
    // package asks for another.
    let s = sandbox();
    std::fs::create_dir_all(s.dir.join("app")).unwrap();
    s.write(
        "app/package.velt",
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"app\", version: \"0.1.0\", velt: \"9.9\" };\n",
    );
    let out = s.velt("app", &["manifest"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(
        err.contains("package.velt asks for velt \"9.9\", but this is velt"),
        "{err}"
    );
    // Run by the launcher, the choice was made there.
    let out = s.velt_with("app", &["manifest"], &[("VELT_LAUNCHER", "/x/bin/velt")]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("asks for velt"), "{err}");
}

/// `velt build --json` (what VS Code's F5 runs): the program's path on success; on failure exit
/// 1, no program, and the errors with their locations (`null` for a non-source failure).
#[test]
fn build_json_reports_the_program_or_the_errors() {
    let s = sandbox();
    let json = |o: &Output| -> serde_json::Value {
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", text(o)))
    };
    std::fs::write(s.dir.join("ok.velt"), "function main() {}\n").unwrap();
    let o = s.velt("", &["build", "ok.velt", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = json(&o);
    assert_eq!(out["errors"], 0, "{out}");
    let exe = Path::new(
        out["executable"]
            .as_str()
            .unwrap_or_else(|| panic!("{out}")),
    );
    assert!(exe.is_absolute() && exe.is_file(), "{out}");

    std::fs::write(
        s.dir.join("bad.velt"),
        "function main() {\n  const x: string = 1;\n}\n",
    )
    .unwrap();
    let o = s.velt("", &["build", "bad.velt", "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let out = json(&o);
    assert_eq!(out["executable"], serde_json::Value::Null, "{out}");
    assert!(out["errors"].as_u64() >= Some(1), "{out}");
    let loc = &out["diagnostics"][0]["location"];
    assert_eq!(
        (loc["file"].as_str(), loc["line"].as_u64()),
        (Some("bad.velt"), Some(2)),
        "{out}"
    );
    assert!(loc["column"].as_u64().is_some(), "{out}");

    let o = s.velt("", &["build", "missing.velt", "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let out = json(&o);
    assert_eq!(out["executable"], serde_json::Value::Null, "{out}");
    let d = &out["diagnostics"][0];
    assert_eq!(d["location"], serde_json::Value::Null, "{out}");
    assert!(
        d["message"].as_str().unwrap().contains("missing.velt"),
        "{out}"
    );
}

#[test]
fn common_mistakes_get_clear_errors() {
    let s = sandbox();
    s.write("hello.velt", "function main() {}\n");
    let err = s.fail("", &["run"]);
    assert!(err.contains("no `package.velt`"), "{err}");
    assert!(
        err.contains("`velt run hello.velt`") && err.contains("velt init"),
        "{err}"
    );
    let err = s.fail("", &["run", "hello"]);
    assert!(
        err.contains("did you mean") && err.contains("hello.velt"),
        "{err}"
    );
    s.new_package("", "util", "lib");
    assert!(s.fail("util", &["build"]).contains("it is a library"));
}

#[test]
fn colors_follow_the_environment() {
    let s = sandbox();
    let run = |env: &[(&str, &str)]| {
        let o = s.velt_with("", &["frobnicate"], env);
        String::from_utf8_lossy(&o.stderr).into_owned()
    };
    let forced = run(&[("CLICOLOR_FORCE", "1")]);
    assert!(forced.contains("\x1b[1;31merror:\x1b[0m"), "{forced}");
    assert!(!run(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")]).contains('\x1b'));
    // Not a terminal: no colors.
    assert!(!run(&[]).contains('\x1b'));
}

/// `velt check` of a package holds modules its entry doesn't reach. Each is initialized after the
/// modules it imports, whatever their names (#6346).
#[test]
fn check_orders_modules_the_entry_does_not_reach_after_their_imports() {
    let s = sandbox();
    let package = |files: &[(&str, &str)]| {
        let _ = std::fs::remove_dir_all(s.dir.join("order"));
        std::fs::create_dir_all(s.dir.join("order/src")).unwrap();
        s.write(
            "order/package.velt",
            "export const pkg: Package = { name: \"order\", version: \"0.1.0\" };\n",
        );
        s.write("order/src/lib.velt", "export function nothing(): void {}\n");
        for (file, text) in files {
            s.write(&format!("order/src/{file}.velt"), text);
        }
    };
    let last = (
        "z",
        "export const box: string[] = [\"box\"];\nexport let n: i64 = box.length as i64;\n",
    );
    package(&[
        (
            "a",
            "import { box } from \"./z\";\n\nexport const mine = box.length;\n",
        ),
        last,
    ]);
    s.ok("order", &["check"]);
    // Through a module between them, and beside a module that imports both.
    package(&[
        (
            "a",
            "import { list } from \"./m\";\n\nexport const all: string[] = [...list, \"a\"];\n",
        ),
        (
            "m",
            "import { box } from \"./z\";\n\nexport const list: string[] = [...box, \"m\"];\n",
        ),
        (
            "b",
            "import { all } from \"./a\";\nimport { box } from \"./z\";\n\nexport const sum = all.length + box.length;\n",
        ),
        last,
    ]);
    s.ok("order", &["check"]);
    // One that imports the entry itself, which then runs first.
    package(&[
        last,
        (
            "cli",
            "import { names } from \"./lib\";\n\nexport const n = names.length;\n",
        ),
    ]);
    s.write(
        "order/src/lib.velt",
        "export const names: string[] = [\"a\"];\n",
    );
    s.ok("order", &["check"]);
}

/// A circle of modules the entry doesn't reach runs as the module that imports it from outside
/// makes it run; a read that is early whichever comes first is reported.
#[test]
fn check_reports_a_circle_of_modules_the_entry_does_not_reach() {
    let s = sandbox();
    std::fs::create_dir_all(s.dir.join("order/src")).unwrap();
    s.write(
        "order/package.velt",
        "export const pkg: Package = { name: \"order\", version: \"0.1.0\" };\n",
    );
    s.write("order/src/lib.velt", "export function nothing(): void {}\n");
    // `b` reads `a`'s array while it starts: right when `b` is imported first, as `user` does.
    s.write(
        "order/src/a.velt",
        "import { later } from \"./b\";\n\nexport const first: string[] = [\"a\"];\nexport function call(): number {\n  return later;\n}\n",
    );
    s.write(
        "order/src/b.velt",
        "import { first } from \"./a\";\n\nexport const later = first.length;\n",
    );
    s.write(
        "order/src/user.velt",
        "import { later } from \"./b\";\n\nexport const used = later;\n",
    );
    s.ok("order", &["check"]);
    // Without `user`, nothing says where it is entered: where it is right, as whoever imports it
    // has to.
    std::fs::remove_file(s.dir.join("order/src/user.velt")).unwrap();
    s.ok("order", &["check"]);
    // Entered at `a`, `b` runs first.
    let err = s.fail("order", &["check", "src/a.velt"]);
    assert!(err.contains("`first` is read before"), "{err}");
    s.write(
        "order/src/a.velt",
        "import { later } from \"./b\";\n\nexport const first: string[] = [`${later}`];\n",
    );
    let err = s.fail("order", &["check"]);
    assert!(err.contains("is read before its initializer runs"), "{err}");
}

/// Two packages under one root are two packages: the one without a C library writes its classes'
/// private fields as Node does, though the other keeps handles in its own.
#[test]
fn a_c_library_is_its_own_package_s_only() {
    let s = sandbox();
    let package = |dir: &str, name: &str, more: &str, file: &str, text: &str| {
        std::fs::create_dir_all(s.dir.join(dir).join("src")).unwrap();
        s.write(
            &format!("{dir}/package.velt"),
            &format!(
                "export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\"{more} }};\n"
            ),
        );
        s.write(&format!("{dir}/src/{file}"), text);
    };
    package(
        "db",
        "acme/db",
        ", native: { c: { c: { unchecked: true } } }",
        "lib.velt",
        "declare c(\"c\") function abs(n: i32): i32;\n\nexport function size(): i32 {\n  // SAFETY: abs reads its argument alone.\n  return unsafe { abs(-3) };\n}\n",
    );
    package(
        "box",
        "acme/box",
        "",
        "lib.velt",
        "export class Box {\n  private secret: i64 = 1;\n  open: i64 = 2;\n\n  sum(): i64 {\n    return this.secret + this.open;\n  }\n}\n",
    );
    package(
        "app",
        "app",
        ", allowNative: [\"acme/db\"], dependencies: { \"acme/db\": { path: \"../db\" }, \"acme/box\": { path: \"../box\" } }",
        "main.velt",
        "import { Box } from \"acme/box\";\nimport { size } from \"acme/db\";\n\nfunction main() {\n  const box = new Box();\n  console.log(JSON.stringify(box), box.sum(), size());\n}\n",
    );
    let o = s.velt("app", &["run"]);
    assert!(o.status.success(), "{}", text(&o));
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(out.trim_end(), "{\"secret\":1,\"open\":2} 3 3");
}
