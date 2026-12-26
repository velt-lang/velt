//! The test files that only declare are built as one program. When that doesn't compile, `velt
//! test` builds them apart, and says so with the program's first error, which may be one that no
//! file has alone; with `--no-fallback` it reports the program's errors and runs nothing.

use std::path::Path;

mod no_window;

/// `velt test` in a directory with `files`: whether it passed, its stdout and its stderr.
fn velt_test(files: &[(&str, &str)], args: &[&str]) -> (bool, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let dir: &Path = dir.path();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["test", "--no-cache"])
        .args(args)
        .current_dir(dir)
        .env("VELT_HOME", dir.join("home"))
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

/// Each compiles alone; one program can't have both types for the property.
const NUMBER: (&str, &str) = (
    "a.test.velt",
    r#"export function test_a() {
  (globalThis as { shared?: number }).shared = 1;
}
"#,
);
const STRING: (&str, &str) = (
    "b.test.velt",
    r#"export function test_b() {
  (globalThis as { shared?: string }).shared = "s";
}
"#,
);
const FINE: (&str, &str) = ("c.test.velt", "export function test_c() {}\n");
const WRONG: (&str, &str) = (
    "d.test.velt",
    "export function test_d() {\n  const n: number = \"text\";\n  console.log(n);\n}\n",
);

/// The lines of `stderr` about files built apart.
fn apart(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|l| l.contains("as one program"))
        .collect()
}

#[test]
fn an_error_of_the_files_together_is_told_in_one_line() {
    let (passed, out, err) = velt_test(&[NUMBER, STRING, FINE], &[]);
    assert!(passed, "{out}{err}");
    for test in ["test_a", "test_b", "test_c"] {
        assert!(out.contains(&format!("ok {test}")), "{out}");
    }
    let lines = apart(&err);
    assert_eq!(lines.len(), 1, "{err}");
    assert!(
        lines[0].starts_with("warning: the 3 test files don't compile as one program"),
        "{err}"
    );
    assert!(
        lines[0].contains(".test.velt:2:") && lines[0].ends_with("error: mismatched types"),
        "{err}"
    );
}

#[test]
fn a_file_with_an_error_of_its_own_is_reported_and_the_others_run() {
    let (passed, out, err) = velt_test(&[NUMBER, FINE, WRONG], &[]);
    assert!(!passed, "{out}{err}");
    assert!(
        out.contains("ok test_a") && out.contains("ok test_c"),
        "{out}"
    );
    let lines = apart(&err);
    assert_eq!(lines.len(), 1, "{err}");
    assert!(lines[0].contains("d.test.velt:2:"), "{err}");
    // In full, from its own build.
    assert!(err.contains("expected f64, found string"), "{err}");
}

#[test]
fn without_the_fallback_the_run_fails_with_the_errors() {
    let (passed, out, err) = velt_test(&[NUMBER, STRING, FINE], &["--no-fallback"]);
    assert!(!passed, "{out}{err}");
    assert!(!out.contains("test_"), "nothing runs: {out}");
    assert!(err.contains("error: mismatched types"), "{err}");
    assert!(
        err.contains("expected f64 | undefined, found string"),
        "{err}"
    );
    assert_eq!(apart(&err).len(), 1, "{err}");
    assert!(err.contains("(`--no-fallback`)"), "{err}");
}

/// Files that compile together: no line, with the option or without.
#[test]
fn files_that_compile_as_one_program_say_nothing() {
    for args in [&[][..], &["--no-fallback"]] {
        let (passed, out, err) = velt_test(&[NUMBER, FINE], args);
        assert!(passed, "{args:?}: {out}{err}");
        assert!(apart(&err).is_empty(), "{args:?}: {err}");
    }
}
