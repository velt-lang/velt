//! `cargo xtask repeat` for Rust integration test files: a changed `crates/<crate>/tests/<name>.rs`
//! is built once (`cargo test --test <name> --no-run`) and its test binary run many times at
//! once, as the `velt test` files and goldens are (crates/xtask/src/repeat.rs). Before this a
//! pull request that changed only such a file repeated nothing ("no test file changed"): #4589
//! edited `crates/veltc/tests/std_scheduler_carry.rs`, ran once on Linux, and failed in its merge
//! train on Windows, where the test waits on how the OS schedules threads.
//!
//! A file that is a module of other test files (`tests/common/…`, a `mod.rs`) is not a test
//! binary, and the binaries of [`CORPUS`] (most sweep a whole corpus) take minutes a run: both are
//! left to the gate's single run.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::check::{cargo, show, workspace_args};

/// Test binaries that check every golden, example, package or std file (or a large sample):
/// one run takes minutes, so the merge queue's single run checks them, not `repeat`. The scaling
/// tests are as long (140 s of CPU time, one test at a time), and all but one of them count
/// work, which is the same in every run.
pub const CORPUS: &[&str] = &[
    "crates/veltc/tests/golden.rs",
    "crates/veltc/tests/wasm_goldens.rs",
    "crates/veltc/tests/llvm_goldens.rs",
    "crates/veltc/tests/eager_std_identity.rs",
    "crates/veltc/tests/debug_vars.rs",
    "crates/veltc/tests/debug_info.rs",
    "crates/veltc/tests/panic_locations.rs",
    "crates/veltc/tests/example_apps.rs",
    "crates/veltc/tests/packages.rs",
    "crates/veltc/tests/std_tests.rs",
    "crates/veltc/tests/bench_programs.rs",
    "crates/veltc/tests/docs.rs",
    "crates/veltc/tests/std_scheduler_goldens.rs",
    "crates/velt_syntax/tests/golden.rs",
    "crates/velt_syntax/tests/robustness.rs",
    "crates/velt_syntax/tests/bench.rs",
    "crates/velt_fmt/tests/corpus.rs",
    "crates/velt_sema/tests/goldens.rs",
    "crates/velt_sema/tests/m2_goldens.rs",
    "crates/velt_sema/tests/m3_goldens.rs",
    "crates/velt_sema/tests/scaling.rs",
    "crates/velt_tscompat/tests/oracle.rs",
];

/// Whether `path` is a Rust integration test binary `repeat` runs: `crates/<crate>/tests/<name>.rs`
/// directly in `tests/` (a file in a subdirectory, or `mod.rs`, is a module of other tests), and
/// not one of [`CORPUS`]. xtask's own tests are its unit tests, which the plan runs.
pub fn is_rust_test(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("crates/") else {
        return false;
    };
    let mut parts = rest.split('/');
    let (Some(krate), Some("tests"), Some(file), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    krate != "xtask" && file.ends_with(".rs") && file != "mod.rs" && !CORPUS.contains(&path)
}

/// `crates/<crate>/tests/<name>.rs` → (`crates/<crate>`, `<name>`).
fn parts(file: &str) -> Option<(&str, &str)> {
    let (dir, name) = file.strip_suffix(".rs")?.rsplit_once("/tests/")?;
    Some((dir, name))
}

/// A built test binary of a changed file, and the directory cargo runs it in (its package's).
pub struct Built {
    pub exe: PathBuf,
    pub dir: PathBuf,
}

/// Builds the test binary of `file` (`cargo test --test <name> --no-run`, with the gate's
/// workspace arguments so the features resolve as in its build and nothing compiles twice).
pub fn build(root: &Path, file: &str, dry_run: bool) -> Result<Built, String> {
    let (dir, name) = parts(file).ok_or_else(|| format!("{file}: not a Rust test file"))?;
    let mut cmd = cargo(&["test"]);
    cmd.args(workspace_args())
        .args(["--test", name, "--no-run", "--message-format=json"]);
    println!("\x1b[36m==> build {file}\x1b[0m\n    {}", show(&cmd));
    let dir = root.join(dir);
    if dry_run {
        return Ok(Built {
            exe: PathBuf::from(format!("target/debug/deps/{name}-<hash>")),
            dir,
        });
    }
    let out = cmd
        .current_dir(root)
        .output()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "`{}` failed:\n{}",
            show(&cmd),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let exe = executable(&String::from_utf8_lossy(&out.stdout), file)
        .ok_or_else(|| format!("cargo built no test binary for {file}"))?;
    Ok(Built {
        exe: PathBuf::from(exe),
        dir,
    })
}

/// The executable cargo's JSON messages give for the test target whose source is `file`.
fn executable(messages: &str, file: &str) -> Option<String> {
    messages.lines().find_map(|line| {
        let msg = serde_like_field(line, "src_path")?.replace('\\', "/");
        let is_test = line.contains(r#""kind":["test"]"#);
        (is_test && msg.ends_with(file))
            .then(|| serde_like_field(line, "executable"))
            .flatten()
    })
}

/// The string value of `key` in one line of cargo's JSON (escapes `\\` and `\"` undone).
fn serde_like_field(line: &str, key: &str) -> Option<String> {
    let start = line.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let mut out = String::new();
    let mut chars = line[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            c => out.push(c),
        }
    }
    None
}

/// One run of a built test binary: every test in it, as `cargo test` runs them (in the package's
/// directory, with `CARGO_MANIFEST_DIR` set), and the runtime prebuilt as in the gate.
pub fn command(built: &Built) -> Command {
    let mut c = Command::new(&built.exe);
    c.current_dir(&built.dir)
        .env("CARGO_MANIFEST_DIR", &built.dir);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_binaries_are_files_directly_in_a_tests_directory() {
        assert!(is_rust_test("crates/veltc/tests/std_scheduler_carry.rs"));
        assert!(is_rust_test("crates/velt_common/tests/documented_abi.rs"));
        // Modules of other tests, sources, xtask's own tests and the corpus sweeps are not.
        assert!(!is_rust_test("crates/veltc/tests/common/mod.rs"));
        assert!(!is_rust_test(
            "crates/velt_sema/tests/common/process_work.rs"
        ));
        assert!(!is_rust_test("crates/veltc/tests/mod.rs"));
        assert!(!is_rust_test("crates/veltc/src/driver.rs"));
        assert!(!is_rust_test("crates/xtask/tests/plan.rs"));
        assert!(!is_rust_test("crates/veltc/tests/golden.rs"));
        assert!(!is_rust_test("crates/velt_sema/tests/scaling.rs"));
        assert!(!is_rust_test("crates/veltc/tests/golden.velt"));
        assert!(!is_rust_test("tests/golden/lang/a.rs"));
    }

    #[test]
    fn every_corpus_sweep_is_a_test_file_of_the_repository() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for file in CORPUS {
            assert!(
                root.join(file).is_file(),
                "{file} is gone: drop it from CORPUS"
            );
        }
    }

    #[test]
    fn the_executable_is_the_changed_files_test_target() {
        let messages = [
            r#"{"reason":"compiler-artifact","target":{"kind":["lib"],"src_path":"/r/crates/veltc/src/lib.rs"},"executable":null}"#,
            r#"{"reason":"compiler-artifact","target":{"kind":["test"],"src_path":"/r/crates/velt_syntax/tests/golden.rs"},"executable":"/t/golden-1"}"#,
            r#"{"reason":"compiler-artifact","target":{"kind":["test"],"src_path":"C:\\r\\crates\\veltc\\tests\\std_scheduler_carry.rs"},"executable":"C:\\t\\std_scheduler_carry-2.exe"}"#,
        ]
        .join("\n");
        assert_eq!(
            executable(&messages, "crates/veltc/tests/std_scheduler_carry.rs").as_deref(),
            Some(r"C:\t\std_scheduler_carry-2.exe")
        );
        assert_eq!(
            executable(&messages, "crates/velt_syntax/tests/golden.rs").as_deref(),
            Some("/t/golden-1")
        );
        assert_eq!(executable(&messages, "crates/veltc/tests/golden.rs"), None);
        assert_eq!(
            parts("crates/veltc/tests/std_scheduler_carry.rs"),
            Some(("crates/veltc", "std_scheduler_carry"))
        );
    }
}
