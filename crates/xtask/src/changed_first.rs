//! The goldens and tests a merge train's or queue entry's change adds or edits run first in their
//! shards, so one that fails shows minutes after the build instead of anywhere in the run (a
//! stale `.err` file showed after 40 minutes, a broken test helper after 18, the trains of
//! 2026-12-22 and 23). `cargo xtask affected --github` prints the list as `changed_tests`, and
//! the shards get it as [`VAR`]:
//!
//! - the golden test (crates/veltc/tests/golden_first) checks the listed goldens of its shard
//!   before the others, and stops when one of them fails;
//! - the unit and integration tests run with a copy of .config/nextest.toml that gives the listed
//!   tests the highest priority ([`nextest_config`]); the `queue` profile stops at the first
//!   failure.
//!
//! Only the order changes: a shard's tests are the same with and without the list, so a wrong or
//! a shortened list costs time, never a test.

use std::collections::BTreeSet;
use std::path::Path;

use crate::graph::Graph;
use crate::plan::Plan;

/// The variable that carries the list to the shards, comma-separated: goldens by their path (or
/// `<directory>/`), test binaries as `test:<package>::<binary>`, unit test modules as
/// `unit:<package>::<module path>`, and whole packages as `package:<name>`.
pub const VAR: &str = "VELT_CHANGED_TESTS";

/// The list's most bytes (Windows allows 32,767 characters for a process's whole environment):
/// what comes after them runs in its usual place.
const MAX_BYTES: usize = 12_000;

/// What to run first for a change to `paths`: the tests in them, then the goldens and tests of
/// `os_extra` ([`crate::os_subset::changed_tests`], which knows the goldens' helpers and data).
pub fn entries(
    root: &Path,
    graph: &Graph,
    paths: &[String],
    os_extra: &BTreeSet<String>,
) -> Vec<String> {
    let mut tests = BTreeSet::new();
    for path in paths {
        if path.starts_with("packages/") && path.ends_with(".test.velt") {
            tests.insert("test:veltc::packages".to_string());
        }
        let Some((dir, rest)) = (path.strip_prefix("crates/")).and_then(|r| r.split_once('/'))
        else {
            continue;
        };
        let Some(package) = graph.dirs.get(dir) else {
            continue;
        };
        if let Some(file) = rest.strip_prefix("tests/") {
            let name = file.split('/').next().unwrap_or(file);
            let name = name.strip_suffix(".rs").unwrap_or(name);
            let tests_dir = root.join("crates").join(dir).join("tests");
            if tests_dir.join(format!("{name}.rs")).is_file() {
                tests.insert(format!("test:{package}::{name}"));
            } else if package != "veltc" && file.contains('/') {
                // A module the package's tests share (`veltc`'s are resolved to their users in
                // `os_extra`).
                tests.insert(format!("package:{package}"));
            }
        } else if let Some(module) = rest.strip_prefix("src/").and_then(unit_test_module) {
            tests.insert(format!("unit:{package}::{module}"));
        }
    }
    let mut goldens = vec![];
    for entry in os_extra {
        if let Some(binary) = entry.strip_prefix("veltc:") {
            tests.insert(format!("test:veltc::{binary}"));
        } else if !entry.starts_with("package:") {
            goldens.push(entry.clone());
        }
    }
    tests.into_iter().chain(goldens).collect()
}

/// The module path of a file of unit tests below a crate's `src/` (`throws/walk_tests.rs` →
/// `throws::walk_tests`), `None` for any other file.
fn unit_test_module(file: &str) -> Option<String> {
    let path = file.strip_suffix(".rs")?;
    let path = path.strip_suffix("/mod").unwrap_or(path);
    let is_test = |part: &str| part == "tests" || part.ends_with("_tests");
    path.split('/')
        .any(is_test)
        .then(|| path.replace('/', "::"))
}

/// The `changed_tests` line for `$GITHUB_OUTPUT`, cut after [`MAX_BYTES`].
pub fn github_line(plan: &Plan) -> String {
    let mut list = String::new();
    for entry in &plan.changed_first {
        if list.len() + entry.len() >= MAX_BYTES {
            break;
        }
        if !list.is_empty() {
            list.push(',');
        }
        list.push_str(entry);
    }
    format!("changed_tests={list}\n")
}

/// The nextest filterset of the list's tests that `root` has, `None` if there are none. nextest
/// rejects a filter that names a binary or package it doesn't know, so those are checked here.
fn filterset(root: &Path, graph: &Graph, list: &str) -> Option<String> {
    let dir_of = |package: &str| graph.dirs.iter().find(|(_, p)| *p == package).map(|e| e.0);
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let mut parts = vec![];
    for entry in list.split(',').map(str::trim) {
        let Some((kind, name)) = entry.split_once(':') else {
            continue;
        };
        let (package, rest) = name.split_once("::").unwrap_or((name, ""));
        let Some(dir) = dir_of(package) else {
            continue;
        };
        match kind {
            "test" if word(rest) => {
                let file = root.join(format!("crates/{dir}/tests/{rest}.rs"));
                if file.is_file() {
                    parts.push(format!("binary_id(={package}::{rest})"));
                }
            }
            "unit" if !rest.is_empty() && rest.split("::").all(word) => {
                parts.push(format!("(package(={package}) & test(/^{rest}::/))"));
            }
            "package" if rest.is_empty() => parts.push(format!("package(={package})")),
            _ => {}
        }
    }
    (!parts.is_empty()).then(|| parts.join(" | "))
}

/// .config/nextest.toml (`config`) with the tests of `list` first in `profile`. A profile's own
/// overrides win over the default profile's, and `100` is nextest's highest priority; the
/// repository's slowest tests have less.
pub fn nextest_config(
    root: &Path,
    graph: &Graph,
    config: &str,
    profile: &str,
    list: &str,
) -> Option<String> {
    let filter = filterset(root, graph, list)?;
    Some(format!(
        "{config}\n[[profile.{profile}.overrides]]\nfilter = '{filter}'\npriority = 100\n"
    ))
}

/// Writes that configuration for the list in [`VAR`] below `target` and returns its path, for
/// nextest's `--config-file`; `None` when the list names no test here.
pub fn write_nextest_config(
    root: &Path,
    target: &Path,
    profile: &str,
) -> Result<Option<String>, String> {
    let list = std::env::var(VAR).unwrap_or_default();
    if list.trim().is_empty() {
        return Ok(None);
    }
    let source = root.join(".config/nextest.toml");
    let config =
        std::fs::read_to_string(&source).map_err(|e| format!("{}: {e}", source.display()))?;
    let graph = Graph::load(root)?;
    let Some(text) = nextest_config(root, &graph, &config, profile, &list) else {
        return Ok(None);
    };
    let file = target.join("nextest-changed-first.toml");
    std::fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
    std::fs::write(&file, text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(file.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn list(paths: &[&str], os_extra: &[&str]) -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        let os_extra = os_extra.iter().map(|e| e.to_string()).collect();
        entries(&root(), &Graph::load(&root()).unwrap(), &paths, &os_extra)
    }

    #[test]
    fn a_changes_tests_come_first_then_its_goldens() {
        assert_eq!(
            list(
                &[
                    "crates/velt_syntax/tests/robustness.rs",
                    "crates/velt_syntax/tests/deleted_since.rs",
                    "crates/velt_syntax/tests/common/mod.rs",
                    "crates/velt_sema/src/throws/walk_tests.rs",
                    "crates/velt_sema/src/throws/mod.rs",
                    "packages/vpm/tests/lock.test.velt",
                    "docs/internals/README.md",
                ],
                &[
                    "package:velt_syntax",
                    "tests/golden/lang/a.velt",
                    "veltc:units"
                ],
            ),
            [
                "package:velt_syntax",
                "test:velt_syntax::robustness",
                "test:veltc::packages",
                "test:veltc::units",
                "unit:velt_sema::throws::walk_tests",
                "tests/golden/lang/a.velt",
            ]
        );
    }

    #[test]
    fn unit_test_modules_are_files_named_for_tests() {
        let module = |f: &str| unit_test_module(f);
        assert_eq!(module("a/tests/mod.rs").as_deref(), Some("a::tests"));
        assert_eq!(module("a/tests/b.rs").as_deref(), Some("a::tests::b"));
        assert_eq!(module("plan_tests.rs").as_deref(), Some("plan_tests"));
        assert_eq!(module("latests.rs"), None);
        assert_eq!(module("a/tests/data.txt"), None);
    }

    #[test]
    fn the_config_puts_the_tests_that_exist_first_in_the_profile() {
        let graph = Graph::load(&root()).unwrap();
        let config = |list: &str| nextest_config(&root(), &graph, "# config", "queue", list);
        let text = config(
            "package:velt_opt,package:gone,test:veltc::units,test:veltc::gone,test:gone::units,\
             unit:velt_sema::throws::walk_tests,unit:velt_sema::a'b,tests/golden/lang/a.velt",
        )
        .unwrap();
        assert_eq!(
            text,
            "# config\n[[profile.queue.overrides]]\nfilter = 'package(=velt_opt) | \
             binary_id(=veltc::units) | (package(=velt_sema) & test(/^throws::walk_tests::/))'\n\
             priority = 100\n"
        );
        assert_eq!(config("tests/golden/lang/a.velt,test:veltc::gone"), None);
        assert_eq!(config(""), None);
    }

    /// The changed tests start before the slowest ones, which start before the rest.
    #[test]
    fn nothing_the_queue_runs_has_the_changed_tests_priority() {
        let config = std::fs::read_to_string(root().join(".config/nextest.toml")).unwrap();
        let queue = config
            .split("\n[[")
            .filter(|t| !t.starts_with("profile.nightly."));
        for table in queue {
            assert!(!table.contains("priority = 100"), "{table}");
        }
        assert!(config.contains("priority = 90"));
    }

    #[test]
    fn a_long_list_is_cut_between_entries() {
        let mut plan = Plan::everything("test");
        plan.changed_first = (0..1000)
            .map(|i| format!("tests/golden/lang/golden_{i}.velt"))
            .collect();
        let line = github_line(&plan);
        assert!(line.len() < MAX_BYTES + 20 && line.len() > MAX_BYTES - 100);
        assert!(line.starts_with("changed_tests=tests/golden/lang/golden_0.velt,"));
        assert!(line.ends_with(".velt\n"));
        plan.changed_first.clear();
        assert_eq!(github_line(&plan), "changed_tests=\n");
    }

    /// The list reaches every job that runs a shard, under the name xtask and the golden test read.
    #[test]
    fn the_workflows_pass_the_list_to_the_shards() {
        let read = |p: &str| std::fs::read_to_string(root().join(p)).unwrap();
        let ci = read(".github/workflows/ci.yml");
        assert!(ci.contains("changed_tests: ${{ steps.plan.outputs.changed_tests }}"));
        let passed = "changed: ${{ needs.queue-plan.outputs.changed_tests }}";
        assert_eq!(ci.matches(passed).count(), 2, "ci.yml: `{passed}`");
        for shards in ["queue-goldens.yml", "queue-tests.yml"] {
            let text = read(&format!(".github/workflows/{shards}"));
            assert!(
                text.contains(&format!("{VAR}: ${{{{ inputs.changed }}}}")),
                "{shards}"
            );
        }
        assert!(read("crates/veltc/tests/golden_first/mod.rs").contains(&format!("\"{VAR}\"")));
        // Neither list is part of what a golden's run checks: one in the key made every train
        // with changed tests build and run again what the train before had passed.
        let floor = read("crates/veltc/tests/golden_skip/floor.rs");
        for list in [VAR, crate::os_subset::EXTRA_VAR] {
            assert!(floor.contains(&format!("    \"{list}\",\n")), "{list}");
        }
    }
}
