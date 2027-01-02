//! `velt test` keeps the results of test files whose program didn't change and reaches nothing
//! outside itself (#1855 step 3): a pure file's report comes back as `(cached)`, a file that
//! reads the clock runs every time and says so, a change runs the file again, and a failure is
//! never kept.

use std::path::PathBuf;
use std::process::Output;

mod no_window;
mod test_dir;

struct Package {
    _tmp: test_dir::TestDir,
    dir: PathBuf,
}

fn package() -> Package {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path().to_path_buf();
    let p = Package { _tmp: tmp, dir };
    p.write(
        "package.velt",
        "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n",
    );
    p.write("src/lib.velt", &lib("a + b"));
    p.write("tests/pure.test.velt", &pure_test(5));
    p.write(
        "tests/clock.test.velt",
        "import { expect } from \"velt/test\";\n\nexport function test_clock() {\n  expect(Date.now() > 0).toBe(true);\n}\n",
    );
    p
}

fn lib(body: &str) -> String {
    format!("export function add(a: number, b: number): number {{\n  return {body};\n}}\n")
}

fn pure_test(expected: i32) -> String {
    format!(
        "import {{ add }} from \"../src/lib\";\nimport {{ expect }} from \"velt/test\";\n\nexport function test_add() {{\n  expect(add(2, 3)).toBe({expected});\n}}\n"
    )
}

impl Package {
    fn write(&self, rel: &str, text: &str) {
        let path = self.dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn test(&self, args: &[&str]) -> Output {
        self.test_with(args, &[])
    }

    fn test_with(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.arg("test")
            .args(args)
            .current_dir(&self.dir)
            .env("VELT_HOME", self.dir.join("home"))
            .env("VELT_REGISTRY", self.dir.join("home").join("registry"))
            .env_remove("VELT_LAUNCHER")
            .env_remove("VELT_RC_STATS");
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    /// The `running` lines of a `velt test` that must pass, paths relative to the package.
    fn running(&self, args: &[&str]) -> Vec<String> {
        self.lines(&self.test(args))
    }

    /// The `running` lines of `o`, as [`Package::running`] gives them.
    fn lines(&self, o: &Output) -> Vec<String> {
        let out = String::from_utf8_lossy(&o.stdout).replace('\\', "/");
        assert!(
            o.status.success(),
            "{out}{}",
            String::from_utf8_lossy(&o.stderr)
        );
        // From `tests/` on: the printed path may be the canonical one (`/private/var/…`).
        out.lines()
            .filter_map(|l| l.strip_prefix("running "))
            .map(|l| l[l.find("tests/").unwrap_or(0)..].to_string())
            .collect()
    }
}

const CLOCK: &str = "tests/clock.test.velt (ran: not cacheable, it uses the clock)";

#[test]
#[cfg_attr(windows, ignore = "#8688")]
fn pure_test_files_are_not_run_again_until_their_program_changes() {
    let p = package();
    assert_eq!(p.running(&[]), [CLOCK, "tests/pure.test.velt"]);
    assert_eq!(p.running(&[]), [CLOCK, "tests/pure.test.velt (cached)"]);

    // A change in what the pure test's program imports runs it again, and keeps the new result.
    p.write("src/lib.velt", &lib("b + a"));
    assert_eq!(p.running(&[]), [CLOCK, "tests/pure.test.velt"]);
    assert_eq!(p.running(&[]), [CLOCK, "tests/pure.test.velt (cached)"]);

    // `--no-cache` runs and says nothing of either.
    assert_eq!(
        p.running(&["--no-cache"]),
        ["tests/clock.test.velt", "tests/pure.test.velt"]
    );
}

#[test]
fn a_failure_is_never_kept() {
    let p = package();
    p.write("tests/pure.test.velt", &pure_test(6));
    for _ in 0..2 {
        let o = p.test(&[]);
        let out = String::from_utf8_lossy(&o.stdout);
        assert!(!o.status.success(), "{out}");
        assert!(
            out.contains("FAILED test_add") && !out.contains("(cached)"),
            "{out}"
        );
    }
}

/// A result kept without the leak check (`VELT_RC_STATS=1`) doesn't stand for a run with it.
#[test]
#[cfg_attr(windows, ignore = "#8688")]
fn the_leak_check_runs_what_an_ordinary_run_kept() {
    let p = package();
    assert!(p.test(&[]).status.success());
    assert!(String::from_utf8_lossy(&p.test(&[]).stdout).contains("pure.test.velt (cached)"));
    let o = p.test_with(&[], &[("VELT_RC_STATS", "1")]);
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(!out.contains("pure.test.velt (cached)"), "{out}");
}

/// The file system is outside the program: what it reads isn't covered by the program's bytes.
/// std's `existsSync` calls the C library's `stat` (or Win32's `CreateFileW`), which only the
/// file system makes, so the test file's line names it, every run.
#[test]
fn a_test_reaching_the_file_system_runs_every_time() {
    let p = package();
    p.write(
        "tests/sys.test.velt",
        "import { expect } from \"velt/test\";\nimport { existsSync } from \"velt/fs\";\n\nexport function test_exists() {\n  expect(existsSync(\"no-such-file.txt\")).toBe(false);\n}\n",
    );
    for _ in 0..2 {
        let running = p.running(&[]);
        let sys = running
            .iter()
            .find(|l| l.starts_with("tests/sys.test.velt"));
        assert!(
            sys.is_some_and(|l| l.contains("not cacheable") && l.contains("the file system")),
            "{running:?}"
        );
    }
}

/// A test file's own function named like the harness's registrations (`__velt_r7`) is that file's
/// code: what it reaches counts, it isn't taken for another file's registration.
#[test]
#[cfg_attr(windows, ignore = "#8688")]
fn a_function_named_like_a_registration_is_the_files_own_code() {
    let p = package();
    p.write("data.txt", "a");
    p.write(
        "tests/s.test.velt",
        "import { expect } from \"velt/test\";\nimport { readFileSync } from \"velt/fs\";\n\nfunction __velt_r7(): string {\n  return readFileSync(\"data.txt\");\n}\n\nexport function test_s() {\n  expect(__velt_r7()).toBe(\"a\");\n}\n",
    );
    for _ in 0..2 {
        let running = p.running(&[]);
        assert!(
            running.contains(
                &"tests/s.test.velt (ran: not cacheable, it uses the file system)".to_string()
            ),
            "{running:?}"
        );
    }
}

/// Tests that print, use the prebuilt hooks of strings, numbers, regular expressions and maps, wait
/// for promises and timers, beside ones that read the clock or the file system, the clock in a task
/// of its own too. The same are kept whether std's hooks and the executor are in the program or in
/// objects it links, whose entries the program only declares.
#[test]
#[cfg_attr(windows, ignore = "#8688")]
fn std_s_objects_are_no_input() {
    let p = package();
    std::fs::remove_file(p.dir.join("tests/clock.test.velt")).unwrap();
    for (name, body) in [
        ("log", "export function test_log() {\n  console.log(\"x\", [1, 2.5], { a: 1 });\n}\n"),
        (
            "hooks",
            "export function test_hooks() {\n  const m = new Map<string, number>();\n  m.set(\"a-b\".replace(\"-\", \"+\").toUpperCase(), 1);\n  assertEq([...m.keys()].join(\"|\").padStart(4, \".\"), \".A+B\");\n  assertEq((1.256).toFixed(2), \"1.26\");\n  assertEq(/a(\\d+)/.exec(\"xa12\")![1], \"12\");\n}\n",
        ),
        (
            "promises",
            "export async function test_promises() {\n  const r = await Promise.all([Promise.resolve(2), Promise.resolve(3)]);\n  assertEq(r[1], 3);\n  await new Promise<void>((done) => {\n    setTimeout(() => done(), 1);\n  });\n}\n",
        ),
        (
            "task_clock",
            "async function later(): Promise<number> {\n  await Promise.resolve(1);\n  return Date.now();\n}\n\nexport async function test_task_clock() {\n  const r = await Promise.all([later(), later()]);\n  assert(r[0] > 0);\n}\n",
        ),
        (
            "file",
            "import { existsSync } from \"velt/fs\";\n\nexport function test_file() {\n  assert(!existsSync(\"no-such-file.txt\"));\n}\n",
        ),
    ] {
        p.write(&format!("tests/{name}.test.velt"), body);
    }
    let want = [
        "tests/file.test.velt (ran: not cacheable, it uses the file system)",
        "tests/hooks.test.velt (cached)",
        "tests/log.test.velt (cached)",
        "tests/promises.test.velt (cached)",
        "tests/pure.test.velt (cached)",
        "tests/task_clock.test.velt (ran: not cacheable, it uses the clock)",
    ];
    let cache = p.dir.join("cache");
    let cache = cache.to_str().unwrap();
    let run = |hooks: &str, args: &[&str]| {
        let env = [("VELT_BUILD_CACHE", cache), ("VELT_PREBUILT_HOOKS", hooks)];
        p.lines(&p.test_with(args, &env))
    };
    run("0", &[]);
    assert_eq!(run("0", &[]), want, "std in the program");
    // Make the objects, then a build that links them: its first line of a file runs it.
    p.write("src/lib.velt", &lib("b + a"));
    run("fill", &[]);
    p.write("src/lib.velt", &lib("a + b + 0"));
    run("1", &[]);
    assert_eq!(run("1", &[]), want, "std's objects");
}
