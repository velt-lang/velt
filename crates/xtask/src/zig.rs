//! Which test runs build a package's C `sources`, which takes the pinned zig (#2385): only the CI
//! jobs that run them get it from the Actions cache (.github/actions/zig, which sets `VELT_ZIG`),
//! so no other pull request or queue job restores it, and none downloads it from ziglang.org on
//! first use either. Cargo's compiler doesn't download it (`velt` does that, packages/velt-cli), so
//! a rule that misses a test fails it on a machine without one; on a developer's,
//! [`provide`] gets it.
//!
//! A `--full` plan selects every such test, so the merge queue's checks and goldens, the checks
//! after merging on Windows and macOS, the nightly gate and the release gate get zig whenever
//! they run. The tests that check through zig for every target are another matter: the
//! `c-headers` job runs them (crates/xtask/src/c_headers.rs, `VELT_ZIG_TESTS`).

use std::path::Path;
use std::process::Command;

use crate::check::{exe, target_dir};
use crate::plan::{Goldens, Plan, Veltc};

/// The repository's packages with C `sources` (`packages/<name>/`).
pub const PACKAGES: &[&str] = &["gui", "sqlite"];

/// Those of [`PACKAGES`] whose C sources build only for Linux (packages/gui: GLFW's X11 backend,
/// until its macOS and Windows backends come), whose bundle the goldens' step builds on Linux
/// hosts only. No golden depends on them.
pub const LINUX_ONLY: &[&str] = &["gui"];

/// The packages whose bundle the goldens' step builds on a host running `os` (`std::env::consts::OS`).
pub fn bundled_on(os: &str) -> Vec<&'static str> {
    (PACKAGES.iter().copied())
        .filter(|p| os == "linux" || !LINUX_ONLY.contains(p))
        .collect()
}

/// The programs outside `packages/` that depend on one of [`PACKAGES`] by path and are tests
/// themselves, by directory: an example app's `velt test` (`example_apps`) and its goldens
/// (`demo*.velt` with an `.out`). The benchmarks that do (bench/chat, bench/db, bench/feed,
/// bench/sqlite) are compiled by `bench_programs` and are no test file of their own.
pub const DEPENDENTS: &[&str] = &[
    "examples/apps/counter-window/",
    "examples/apps/gui-tsx-poc/",
    "examples/apps/todo-api/",
];

/// The `veltc` test binaries that build C sources with zig: each package's `velt test`
/// (`packages`), the example apps' (`example_apps`) and the benchmarks (`bench_programs`), and
/// the tests whose C helpers call into Velt (`c_callbacks`, `c_completion`, `c_export_async`,
/// `c_export_start`, `foreign_loop`), which aren't the `c-headers` job's (crates/xtask/src/
/// c_headers.rs `TESTS`). Without zig those skip (tests/zig_env), so in CI a test run whose plan
/// selects one and has no `VELT_ZIG` fails instead ([`provide`]).
pub const BINARIES: &[&str] = &[
    "packages",
    "example_apps",
    "bench_programs",
    "c_callbacks",
    "c_completion",
    "c_export_async",
    "c_export_start",
    "foreign_loop",
];

/// Whether the plan's tests (the `test` part) build C `sources`.
pub fn tests(plan: &Plan) -> bool {
    match &plan.veltc {
        Veltc::All => true,
        Veltc::Some(binaries) => BINARIES.iter().any(|b| binaries.contains(*b)),
        Veltc::None => false,
    }
}

/// Whether the plan's goldens (the `golden` part) build C `sources`: a `VELT_GOLDEN` filter is a
/// substring of the path, and the plan's filters are path prefixes.
pub fn goldens(plan: &Plan) -> bool {
    match &plan.goldens {
        Goldens::All => true,
        Goldens::Matching(filters) => filters.iter().any(|f| {
            DEPENDENTS
                .iter()
                .any(|d| d.starts_with(f.as_str()) || f.starts_with(d))
        }),
        Goldens::None => false,
    }
}

/// Sets `VELT_ZIG` for what this run starts, when the `tests` or `goldens` it runs build C
/// `sources` and it names none: the pinned zig in `$VELT_HOME` (`~/.velt`), where `velt` keeps it
/// too, downloaded on first use. Where that fails the run goes on, and the tests that need it say so.
/// In CI, a test run that needs it and names none fails instead: those tests would skip, and pass
/// with nothing run (tests/zig_env), so the job lacks `.github/actions/zig`.
pub fn provide(root: &Path, plan: &Plan, run_tests: bool, run_goldens: bool) -> Result<(), String> {
    let has = std::env::var_os("VELT_ZIG").is_some_and(|z| !z.is_empty());
    let ci = std::env::var_os("CI").is_some_and(|v| !v.is_empty());
    if missing_in_ci(ci, run_tests && tests(plan), has) {
        return Err(
            "this CI job's tests build C sources with zig (crates/xtask/src/zig.rs \
             BINARIES), but VELT_ZIG isn't set: give the job .github/actions/zig"
                .into(),
        );
    }
    let needed = (run_tests && tests(plan)) || (run_goldens && goldens(plan));
    if !needed || has {
        return Ok(());
    }
    let Some(home) = velt_home() else {
        return Ok(());
    };
    let script = Command::new("bash")
        .arg("scripts/fetch-zig.sh")
        .arg(home)
        .current_dir(root)
        .stderr(std::process::Stdio::inherit())
        .output();
    match script {
        Ok(o) if o.status.success() => {
            std::env::set_var("VELT_ZIG", String::from_utf8_lossy(&o.stdout).trim());
        }
        _ => println!(
            "note: scripts/fetch-zig.sh failed, so tests that build C sources need VELT_ZIG."
        ),
    }
    Ok(())
}

/// Whether a run in CI (`ci`) whose tests need zig (`needed`) has none (`!has`).
fn missing_in_ci(ci: bool, needed: bool, has: bool) -> bool {
    ci && needed && !has
}

/// `$VELT_HOME`, else `~/.velt`.
fn velt_home() -> Option<std::path::PathBuf> {
    let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    var("VELT_HOME").map(Into::into).or_else(|| {
        let home = var("HOME").or_else(|| var("USERPROFILE"))?;
        Some(Path::new(&home).join(".velt"))
    })
}

/// The steps that build the C bundles the plan's goldens link, before the goldens start: in each
/// of [`PACKAGES`], `velt native build` writes `target/velt-native/<host>`, where a dependent's
/// build looks for it and finds it current. Its key covers neither the package's path nor the
/// profile, so the debug and release builds of a golden use it, and so does a build that reached
/// the package by its canonical path. A step has no time limit, while the golden harness gives
/// each build 120 s to catch hangs, and a cold build of SQLite on a Windows shard takes longer
/// (#2347). With the bundle cache warm, a step only hashes the sources.
pub fn bundle_builds(root: &Path, plan: &Plan) -> Vec<(String, Command)> {
    if !goldens(plan) {
        return vec![];
    }
    let velt = target_dir(root).join("debug").join(exe("velt"));
    (bundled_on(std::env::consts::OS).into_iter())
        .map(|p| {
            let mut build = Command::new(&velt);
            build
                .args(["native", "build"])
                .current_dir(root.join("packages").join(p));
            (
                format!("C bundle of packages/{p}, before the goldens"),
                build,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("repository root")
    }

    /// A veltc test file that skips without zig (`mod zig_env;`) runs with it somewhere on a pull
    /// request: in the `c-headers` job (`c_headers::TESTS`) or in a test job given zig
    /// ([`BINARIES`]). Else it passes there with nothing run.
    #[test]
    fn every_test_that_needs_zig_gets_it() {
        let dir = root().join("crates/veltc/tests");
        let mut missing = vec![];
        for e in std::fs::read_dir(&dir)
            .expect("crates/veltc/tests")
            .flatten()
        {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            if text.contains("\nmod zig_env;")
                && !crate::c_headers::TESTS.contains(&name.as_ref())
                && !BINARIES.contains(&name.as_ref())
            {
                missing.push(name.into_owned());
            }
        }
        assert!(
            missing.is_empty(),
            "these skip without zig and no pull request job gives it: add them to zig::BINARIES: {missing:?}"
        );
    }

    #[test]
    fn a_ci_test_run_without_the_zig_it_needs_fails() {
        assert!(missing_in_ci(true, true, false));
        assert!(!missing_in_ci(true, true, true));
        assert!(!missing_in_ci(true, false, false));
        // A developer's run fetches it instead, or skips.
        assert!(!missing_in_ci(false, true, false));
    }

    /// Every file under `dir` (relative to `root`, `/`-separated), skipping build output and
    /// installed dependencies.
    fn files(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !(name.starts_with('.') || name == "target" || name == "node_modules") {
                    files(root, &path, out);
                }
            } else {
                let rel = path.strip_prefix(root).expect("under the root");
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }

    /// The nightly's jobs that run goldens outside the plan (`flake`, every suite, not only the
    /// packages'; `golden-units`) get the pinned zig: on Windows the flake job's goldens' first
    /// round otherwise downloaded zig from inside a program's run, and the programs holding the
    /// download were killed at the harness's 120 s (#4552, #4553).
    #[test]
    fn the_nightly_golden_jobs_have_the_pinned_zig() {
        let text = std::fs::read_to_string(root().join(".github/workflows/nightly.yml"))
            .expect("nightly.yml")
            .replace("\r\n", "\n");
        for name in ["flake", "golden-units"] {
            let job = (text.split(&format!("\n  {name}:\n")).nth(1))
                .unwrap_or_else(|| panic!("no {name} job"));
            // Up to the next job: a line indented by two spaces only.
            let end = (job.match_indices("\n  "))
                .find(|&(i, _)| !job[i + 3..].starts_with([' ', '#', '\n']))
                .map_or(job.len(), |(i, _)| i);
            let job = &job[..end];
            let lines: Vec<&str> = job.lines().collect();
            let at = (lines.iter())
                .position(|l| l.trim() == "- uses: ./.github/actions/zig")
                .unwrap_or_else(|| panic!("the {name} job doesn't use the zig action"));
            let indent = lines[at].len() - lines[at].trim_start().len();
            let step = lines[at + 1..]
                .iter()
                .take_while(|l| l.trim().is_empty() || l.len() - l.trim_start().len() > indent);
            let gated: Vec<&&str> = step.filter(|l| l.trim_start().starts_with("if:")).collect();
            assert!(
                gated.is_empty(),
                "{name}: the zig step runs only sometimes: {gated:?}"
            );
        }
    }

    /// packages/gui's X11 sources don't build for Windows or macOS: the step leaves it out there.
    #[test]
    fn the_goldens_build_linux_only_bundles_on_linux_only() {
        assert_eq!(bundled_on("linux"), PACKAGES);
        for os in ["windows", "macos"] {
            let bundled = bundled_on(os);
            assert!(!bundled.contains(&"gui"), "{os}: {bundled:?}");
            assert!(bundled.contains(&"sqlite"), "{os}: {bundled:?}");
        }
        for p in LINUX_ONLY {
            assert!(PACKAGES.contains(p), "{p} is not in PACKAGES");
        }
    }

    #[test]
    fn packages_lists_every_package_with_c_sources() {
        let root = root();
        let mut found: Vec<String> = std::fs::read_dir(root.join("packages"))
            .expect("packages/")
            .flatten()
            .filter(|e| {
                let manifest = std::fs::read_to_string(e.path().join("package.velt"));
                manifest.is_ok_and(|m| m.contains("sources:"))
            })
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        assert_eq!(found, PACKAGES, "update zig::PACKAGES");
    }

    /// The zig action restores each package's C bundle, built from what its key hashes.
    #[test]
    fn the_zig_action_caches_each_package_s_c_bundle() {
        let action = std::fs::read_to_string(root().join(".github/actions/zig/action.yml"))
            .expect("the zig action");
        for p in PACKAGES {
            for named in [
                format!("packages/{p}/target/velt-native"),
                format!("'packages/{p}/package.velt'"),
                format!("'packages/{p}/native/**'"),
            ] {
                assert!(action.contains(&named), "the zig action names no {named}");
            }
        }
    }

    /// Every use of the zig action passes the same absolute working directory: actions/cache
    /// keys on the literal `path` string, so `./packages/...` and the absolute path are two
    /// caches, and a merge queue entry would never restore the bundle `main` saved.
    #[test]
    fn every_use_of_the_zig_action_names_one_working_directory() {
        let root = root();
        let wanted = "working-directory: ${{ env.DEV_DRIVE_WORKSPACE || github.workspace }}";
        let mut missing = vec![];
        let mut uses = 0;
        for entry in std::fs::read_dir(root.join(".github/workflows"))
            .expect("workflows")
            .flatten()
        {
            let path = entry.path();
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                if line.trim() != "- uses: ./.github/actions/zig" {
                    continue;
                }
                uses += 1;
                let indent = line.len() - line.trim_start().len();
                // The step runs until the next line at the step's indentation or less.
                let named = lines[i + 1..]
                    .iter()
                    .take_while(|l| l.trim().is_empty() || l.len() - l.trim_start().len() > indent)
                    .any(|l| l.trim() == wanted);
                if !named {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    missing.push(format!("{name}:{}", i + 1));
                }
            }
        }
        assert!(uses > 0, "no workflow uses the zig action");
        // GitHub evaluates `${{` in an action's descriptions too (and fails every job that uses
        // it on `env`), which actionlint doesn't check in composite actions.
        let action = std::fs::read_to_string(root.join(".github/actions/zig/action.yml"))
            .expect("the zig action");
        let head = action.split("\nruns:").next().unwrap_or_default();
        assert!(
            !head.contains("${{"),
            "the zig action's descriptions hold an expression"
        );
        assert!(
            missing.is_empty(),
            "these pass no `{wanted}`: {}",
            missing.join(", ")
        );
    }

    /// The golden workflow's build job gets the pinned zig from the cache like its shards: without
    /// it, `check` downloads zig on every run ([`provide`]).
    #[test]
    fn the_golden_build_has_the_pinned_zig() {
        let text = std::fs::read_to_string(root().join(".github/workflows/queue-goldens.yml"))
            .expect("queue-goldens.yml")
            .replace("\r\n", "\n");
        for (job, next, runs) in [
            ("\n  build:\n", "\n  shard:\n", "--pack golden.tar\n"),
            (
                "\n  shard:\n",
                "\n  wasm-shard:\n",
                "--archive golden.tar\n",
            ),
        ] {
            let body = text.split(job).nth(1).expect(job);
            let body = body.split(next).next().unwrap_or_default();
            let zig = body.find("- uses: ./.github/actions/zig\n        if: inputs.zig");
            let zig = zig.unwrap_or_else(|| panic!("{job:?} has no zig step"));
            let check = body.find(runs).expect("the check step");
            assert!(zig < check, "{job:?}: zig comes after the check");
        }
    }

    /// Each program outside `packages/` that depends on a package with C `sources` is a
    /// benchmark (`bench_programs`) or one of the [`DEPENDENTS`].
    #[test]
    fn dependents_lists_every_test_that_depends_on_them() {
        let root = root();
        let mut all = vec![];
        for top in ["tests", "bench", "examples", "docs"] {
            files(&root, &root.join(top), &mut all);
        }
        let mut missing = vec![];
        for manifest in all.iter().filter(|f| f.ends_with("package.velt")) {
            let text = std::fs::read_to_string(root.join(manifest)).expect("manifest");
            let dir = manifest.strip_suffix("package.velt").expect("package.velt");
            let depends = PACKAGES
                .iter()
                .any(|p| text.contains(&format!("packages/{p}\"")));
            let covered = dir.starts_with("bench/") || DEPENDENTS.contains(&dir);
            if depends && !covered {
                missing.push(manifest.clone());
            }
        }
        assert!(
            missing.is_empty(),
            "these depend on a package with C sources: add them to zig::DEPENDENTS:\n{}",
            missing.join("\n")
        );
        for dir in DEPENDENTS {
            assert!(root.join(dir).join("package.velt").is_file(), "{dir}");
        }
    }
}
