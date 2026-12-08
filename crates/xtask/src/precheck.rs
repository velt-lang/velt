//! `cargo xtask precheck`: the mechanical checks that fail most pull requests, on the changed
//! files only, fast enough to run before every push (the `pre-push` hook from
//! `cargo xtask install-hooks` runs it).
//!
//! The changed files are the ones `cargo xtask check` sees (crates/xtask/src/changes.rs). They
//! select:
//! - `cargo fmt --check -p <crates with changed Rust files>` (`--all` when the build
//!   configuration changed);
//! - the gate's own `velt fmt --check std examples packages` when anything under them
//!   changed, or when the formatter (`velt_fmt`) or a crate it depends on did (it takes about a
//!   second, and it picks the `.velt` files and the `.ts`/`.tsx` files of packages exactly as the
//!   gate does);
//! - the file-size rule (crates/xtask/src/file_size.rs) on the changed Rust files;
//! - `cargo clippy -p <changed crates and their dependents> --all-targets -- -D warnings`, or
//!   `--workspace` when the build configuration changed;
//! - `cargo fmt` and clippy of `tests/difftest` when it changed;
//! - the timing lint (crates/xtask/src/timing_lint.rs) on the changed test files and goldens;
//! - the std hook table's tests when std, the table or the sources its guard reads changed
//!   (crates/xtask/src/hook_tests.rs).
//!
//! Every check runs, and the summary lists each failure with how to fix it.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use crate::check::{cargo, exe, show, target_dir, workspace_args};
use crate::file_size;
use crate::graph::Graph;
use crate::hook_tests::HookTests;
use crate::plan::DIFFTEST;
use crate::timing_lint;

/// Changes to these lint the whole workspace.
const WORKSPACE_CONFIG: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    "clippy.toml",
    ".clippy.toml",
    ".cargo/",
];

/// The directories `velt fmt --check` checks (as crates/xtask/src/check.rs does): a change under
/// them runs the same command on them.
const FORMATTED: &[&str] = &["std", "examples", "packages"];

/// The formatter's crate: a change to it or to a crate it depends on can change how the files
/// under [`FORMATTED`] format.
const FORMATTER: &str = "velt_fmt";
/// The std lint: a change to it checks all of std.
const STD_LINT: &str = "scripts/std-lint/";

/// The file-size rule, which veltc's `standards` test includes with `#[path]`.
const FILE_SIZE_RS: &str = "crates/xtask/src/file_size.rs";

/// Which crates a check covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Crates {
    None,
    Packages(BTreeSet<String>),
    Workspace,
}

impl Crates {
    /// `packages`, or the whole workspace when they are all of it.
    fn of(graph: &Graph, packages: BTreeSet<String>) -> Crates {
        if packages.is_empty() {
            Crates::None
        } else if packages.len() == graph.dirs.len() {
            Crates::Workspace
        } else {
            Crates::Packages(packages)
        }
    }

    /// The package arguments for cargo (`None`: nothing to check).
    fn args(&self, root: &Path) -> Option<Vec<String>> {
        match self {
            Crates::None => None,
            Crates::Workspace => Some(workspace_args(root)),
            Crates::Packages(packages) => Some(
                packages
                    .iter()
                    .flat_map(|p| ["-p".into(), p.clone()])
                    .collect(),
            ),
        }
    }
}

/// What a change needs checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// `cargo fmt --check`: the crates with changed Rust files.
    pub rustfmt: Crates,
    /// Clippy: the crates with changed Rust files or manifests, and their dependents.
    pub clippy: Crates,
    /// `velt fmt --check std examples packages`: something under them changed, or the formatter or a
    /// crate it depends on did.
    pub velt_fmt: bool,
    /// Changed Rust files the file-size rule covers.
    pub sized: Vec<String>,
    /// `tests/difftest` changed: its `cargo fmt` and clippy.
    pub difftest: bool,
    /// The std layout and quality rules (scripts/std-lint, docs/internals/design/std-layout.md
    /// §6): the changed std files, or all of std when the lint itself changed.
    pub std_lint: StdLint,
    /// Changed test files and goldens the timing lint covers.
    pub timed: Vec<String>,
    /// The std hook table's tests.
    pub hooks: HookTests,
}

/// What `std-lint` checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StdLint {
    None,
    Files(Vec<String>),
    All,
}

/// The checks for a change touching `paths` (relative, `/`-separated); `exists` says whether a
/// path is still there (deleted files select their crate, but have nothing to format or count).
pub fn select(graph: &Graph, paths: &[String], exists: impl Fn(&str) -> bool) -> Selection {
    let mut sel = Selection {
        rustfmt: Crates::None,
        clippy: Crates::None,
        velt_fmt: false,
        sized: vec![],
        difftest: false,
        std_lint: StdLint::None,
        timed: vec![],
        hooks: HookTests::default(),
    };
    let mut changed = BTreeSet::new();
    let mut formatted = BTreeSet::new();
    let mut workspace = false;
    for path in paths {
        let rust = path.ends_with(".rs") || path.ends_with("Cargo.toml");
        if WORKSPACE_CONFIG
            .iter()
            .any(|c| path == c || (c.ends_with('/') && path.starts_with(c)))
        {
            workspace = true;
        } else if path.starts_with(DIFFTEST) {
            sel.difftest |= rust;
        } else if let Some(rest) = path.strip_prefix("crates/") {
            let dir = rest.split('/').next().unwrap_or("");
            if let (true, Some(name)) = (rust, graph.dirs.get(dir)) {
                changed.insert(name.clone());
                if path.ends_with(".rs") {
                    formatted.insert(name.clone());
                }
            }
            if path == FILE_SIZE_RS {
                changed.insert("veltc".to_string());
            }
        }
        sel.velt_fmt |= FORMATTED.iter().any(|d| {
            path.strip_prefix(d)
                .is_some_and(|rest| rest.starts_with('/'))
        });
        sel.hooks.add(path);
        if path.starts_with(STD_LINT) {
            sel.std_lint = StdLint::All;
        }
        if !exists(path) {
            continue;
        }
        if (path.starts_with("std/") || path.starts_with("packages/")) && path.ends_with(".velt") {
            if let StdLint::None = sel.std_lint {
                sel.std_lint = StdLint::Files(vec![]);
            }
            if let StdLint::Files(files) = &mut sel.std_lint {
                files.push(path.clone());
            }
        }
        if file_size::applies(path) {
            sel.sized.push(path.clone());
        }
        if timing_lint::linted(path) {
            sel.timed.push(path.clone());
        }
    }
    if workspace {
        sel.rustfmt = Crates::Workspace;
        sel.clippy = Crates::Workspace;
    } else {
        sel.rustfmt = Crates::of(graph, formatted);
        sel.clippy = Crates::of(graph, graph.with_dependents(&changed));
    }
    // Clippy covers the changed crates and their dependents: when that includes the formatter,
    // the formatter itself or one of its dependencies changed.
    sel.velt_fmt |= match &sel.clippy {
        Crates::None => false,
        Crates::Workspace => true,
        Crates::Packages(packages) => packages.contains(FORMATTER),
    };
    sel
}

/// One failed check: what failed and how to fix it.
struct Failure {
    check: String,
    fix: String,
}

struct Runner<'a> {
    root: &'a Path,
    failures: Vec<Failure>,
    timings: Vec<(String, f64)>,
}

impl Runner<'_> {
    /// Runs `cmd` in the repository root; a failure is recorded with `fix`.
    fn step(&mut self, name: &str, cmd: &mut Command, fix: impl Into<String>) -> bool {
        println!("\x1b[36m==> {name}\x1b[0m");
        println!("    {}", show(cmd));
        let start = Instant::now();
        let ok = match cmd.current_dir(self.root).status() {
            Ok(status) => status.success(),
            Err(e) => {
                println!("    cannot run it: {e}");
                false
            }
        };
        self.timings
            .push((name.to_string(), start.elapsed().as_secs_f64()));
        if !ok {
            self.fail(name, fix);
        }
        ok
    }

    fn fail(&mut self, check: &str, fix: impl Into<String>) {
        self.failures.push(Failure {
            check: check.to_string(),
            fix: fix.into(),
        });
    }
}

/// Runs the checks `sel` selects. `Err` lists the failures and their fixes.
pub fn run(root: &Path, sel: &Selection, reason: &str) -> Result<(), String> {
    println!("precheck: {reason}");
    crate::old_extension::check(root)?;
    let start = Instant::now();
    let mut r = Runner {
        root,
        failures: vec![],
        timings: vec![],
    };
    // `cargo fmt` names the whole workspace `--all`.
    let fmt_args = match &sel.rustfmt {
        Crates::Workspace => Some(vec!["--all".to_string()]),
        other => other.args(root),
    };
    if let Some(packages) = fmt_args {
        let mut fmt = cargo(&["fmt", "--check"]);
        fmt.args(&packages);
        let fix = format!("run `cargo fmt {}`", packages.join(" "));
        r.step("cargo fmt --check", &mut fmt, fix);
    }
    if sel.velt_fmt {
        velt_fmt(&mut r);
    }
    if sel.std_lint != StdLint::None {
        std_lint(&mut r, &sel.std_lint);
        std_words(&mut r);
    }
    file_sizes(&mut r, &sel.sized);
    timing(&mut r, &sel.timed);
    clippy(&mut r, &sel.clippy);
    for (name, args, fix) in sel.hooks.commands() {
        r.step(name, &mut cargo(&args), fix);
    }
    if sel.difftest {
        let manifest = root.join(DIFFTEST).join("Cargo.toml");
        let mut fmt = cargo(&["fmt", "--check", "--manifest-path"]);
        fmt.arg(&manifest);
        r.step(
            "cargo fmt --check (tests/difftest)",
            &mut fmt,
            "run `cargo fmt --manifest-path tests/difftest/Cargo.toml`",
        );
        let mut lint = cargo(&["clippy", "--manifest-path"]);
        lint.arg(&manifest)
            .args(["--all-targets", "--", "-D", "warnings"]);
        r.step(
            "clippy (tests/difftest)",
            &mut lint,
            "fix the warnings above",
        );
    }
    summary(&r, start.elapsed().as_secs_f64())
}

/// `velt fmt --check std examples packages`, with this checkout's `velt` (built first: a no-op
/// when it is up to date; `--workspace` resolves the features like `cargo xtask check`, so the
/// two never rebuild each other's crates).
fn velt_fmt(r: &mut Runner) {
    let mut build = cargo(&["build", "--quiet", "--workspace", "--bin", "velt"]);
    if !r.step("build velt", &mut build, "fix the build errors above") {
        return;
    }
    let velt = target_dir(r.root).join("debug").join(exe("velt"));
    let mut fmt = Command::new(velt);
    fmt.args(["fmt", "--check"]).args(FORMATTED);
    let fix = format!(
        "fix any parse errors it reports first (`velt fmt` formats only files that parse), then \
         run `cargo run -p veltc --bin velt -- fmt {}` to format the files it lists",
        FORMATTED.join(" ")
    );
    r.step(
        &format!("velt fmt --check {}", FORMATTED.join(" ")),
        &mut fmt,
        fix,
    );
}

/// `scripts/std-lint` on the changed std files (or all of std), with the base revision for its
/// shrink-only allow lists.
fn std_lint(r: &mut Runner, which: &StdLint) {
    let mut build = cargo(&["build", "--quiet", "--workspace", "--bin", "velt"]);
    if !r.step("build velt", &mut build, "fix the build errors above") {
        return;
    }
    let velt = target_dir(r.root).join("debug").join(exe("velt"));
    let mut lint = Command::new(velt);
    lint.current_dir(r.root)
        .args(["run", "scripts/std-lint/main.velt", "--"]);
    // The lists' base: origin/main, else main (std-lint fails on a revision git lacks).
    if let Some(base) = crate::changes::default_base(r.root) {
        lint.args(["--base", &base]);
    }
    if let StdLint::Files(files) = which {
        lint.args(files);
    }
    r.step(
        "std-lint (docs/internals/design/std-layout.md §2, §6)",
        &mut lint,
        "follow the message of each problem: std files live in module folders, an index.velt only \
         re-exports, one exported class per file, at most 400 lines",
    );
}

/// std's list of the on-use words each file names (velt_loader `on_use_named.rs`), made again
/// with this checkout's `velt` and std when std files changed: it prints how many entries were
/// stale, and the list is left changed for the commit, as `cargo fmt` leaves its fixes. Builds
/// read it only while an entry matches its file, so a stale one costs a scan, never a failure.
fn std_words(r: &mut Runner) {
    let velt = target_dir(r.root).join("debug").join(exe("velt"));
    let mut words = Command::new(velt);
    words
        .env("VELT_STD", r.root.join("std"))
        .args(["cache", "std-words", "--write"]);
    r.step(
        "std's list of named words (std/prelude/on_use_words.txt)",
        &mut words,
        "run `cargo run -p veltc --bin velt -- cache std-words --write` and read its error",
    );
}

fn timing(r: &mut Runner, files: &[String]) {
    if files.is_empty() {
        return;
    }
    let name = "timing lint (crates/xtask/src/timing_lint.rs)";
    println!("\x1b[36m==> {name}\x1b[0m");
    let found = timing_lint::check_files(r.root, files);
    for line in &found {
        println!("    {line}");
    }
    if !found.is_empty() {
        r.fail(
            name,
            "wait for what the test observes, or mark a test of time with `// timing: <reason>`",
        );
    }
}

fn file_sizes(r: &mut Runner, files: &[String]) {
    if files.is_empty() {
        return;
    }
    let name = "file sizes (CONTRIBUTING.md \"Coding standards\")";
    println!("\x1b[36m==> {name}\x1b[0m");
    let mut over = vec![];
    for rel in files {
        match std::fs::read_to_string(r.root.join(rel)) {
            Ok(text) => over.extend(file_size::violation(rel, &text)),
            Err(e) => over.push(format!("{rel}: cannot read it: {e}")),
        }
    }
    for line in &over {
        println!("    {line}");
    }
    if !over.is_empty() {
        r.fail(
            name,
            "split each file by concern into a module directory (`expr/mod.rs`, `expr/call.rs`, …)",
        );
    }
}

fn clippy(r: &mut Runner, which: &Crates) {
    let Some(packages) = which.args(r.root) else {
        return;
    };
    let mut cmd = cargo(&["clippy"]);
    cmd.args(&packages)
        .args(["--all-targets", "--", "-D", "warnings"]);
    let fix = format!(
        "fix the warnings above (`cargo clippy --fix {} --all-targets --allow-dirty` fixes some \
         automatically)",
        packages.join(" ")
    );
    r.step("clippy", &mut cmd, fix);
}

fn summary(r: &Runner, total: f64) -> Result<(), String> {
    if r.timings.is_empty() && r.failures.is_empty() {
        println!("precheck: nothing to check");
        return Ok(());
    }
    println!("\nsteps:");
    for (name, secs) in &r.timings {
        println!("  {secs:>6.1}s  {name}");
    }
    println!("  {total:>6.1}s  total");
    if r.failures.is_empty() {
        println!("\x1b[32mprecheck passed\x1b[0m");
        return Ok(());
    }
    let mut msg = String::from("precheck FAILED:");
    for f in &r.failures {
        msg.push_str(&format!("\n  - {}: {}", f.check, f.fix));
    }
    msg.push_str(
        "\nFix them and push again (`git push --no-verify` skips the hook, but CI runs the same checks).",
    );
    Err(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Graph {
        let m = |dir: &str, text: &str| (dir.to_string(), text.to_string());
        Graph::from_manifests(&[
            m("velt_common", "[package]\nname = \"velt_common\"\n"),
            m(
                "velt_syntax",
                "[package]\nname = \"velt_syntax\"\n[dependencies]\nvelt_common.workspace = true\n",
            ),
            m(
                "velt_fmt",
                "[package]\nname = \"velt_fmt\"\n[dependencies]\nvelt_syntax.workspace = true\n",
            ),
            m("xtask", "[package]\nname = \"xtask\"\n"),
        ])
    }

    fn sel(paths: &[&str]) -> Selection {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        select(&graph(), &paths, |p| !p.contains("deleted"))
    }

    fn packages(names: &[&str]) -> Crates {
        Crates::Packages(names.iter().map(|n| n.to_string()).collect())
    }

    #[test]
    fn a_crate_change_lints_it_and_its_dependents() {
        let s = sel(&["crates/velt_syntax/src/lexer.rs"]);
        assert_eq!(s.rustfmt, packages(&["velt_syntax"]));
        assert_eq!(s.clippy, packages(&["velt_fmt", "velt_syntax"]));
        assert_eq!(s.sized, ["crates/velt_syntax/src/lexer.rs"]);
        // velt_fmt depends on velt_syntax: the gate's `velt fmt --check` runs with the new parser.
        assert!(s.velt_fmt);
        assert!(!s.difftest);
        assert!(!sel(&["crates/xtask/src/main.rs"]).velt_fmt);
    }

    #[test]
    fn changed_tests_get_the_timing_lint() {
        let s = sel(&[
            "packages/redis/tests/basic.test.velt",
            "tests/golden/std/timers.velt",
            "tests/golden/lang/timer_order.velt",
            "std/net/listen.velt",
            "tests/std/deleted.test.velt",
        ]);
        assert_eq!(
            s.timed,
            [
                "packages/redis/tests/basic.test.velt",
                "tests/golden/std/timers.velt"
            ]
        );
    }

    #[test]
    fn a_formatter_change_runs_the_gates_velt_fmt() {
        for path in [
            "crates/velt_fmt/src/lib.rs",
            "crates/velt_fmt/Cargo.toml",
            "crates/velt_common/src/span.rs",
            "Cargo.lock",
        ] {
            assert!(sel(&[path]).velt_fmt, "{path}");
        }
    }

    #[test]
    fn every_crate_affected_lints_the_workspace() {
        assert_eq!(
            sel(&["crates/velt_common/src/lib.rs", "crates/xtask/src/main.rs"]).clippy,
            Crates::Workspace
        );
        let s = sel(&["Cargo.lock"]);
        assert_eq!(s.clippy, Crates::Workspace);
        assert_eq!(s.rustfmt, Crates::Workspace);
        assert!(s.sized.is_empty());
        assert_eq!(sel(&[".cargo/config.toml"]).clippy, Crates::Workspace);
    }

    #[test]
    fn a_manifest_change_lints_without_formatting() {
        let s = sel(&["crates/velt_fmt/Cargo.toml"]);
        assert_eq!(s.clippy, packages(&["velt_fmt"]));
        assert_eq!(s.rustfmt, Crates::None);
        assert!(s.sized.is_empty());
    }

    #[test]
    fn std_changes_lint_their_files_and_a_lint_change_lints_all_of_std() {
        let s = sel(&["std/fs/index.velt", "std/deleted.velt", "docs/README.md"]);
        assert_eq!(s.std_lint, StdLint::Files(vec!["std/fs/index.velt".into()]));
        assert_eq!(sel(&["crates/xtask/src/main.rs"]).std_lint, StdLint::None);
        assert_eq!(
            sel(&["std/fs/index.velt", "scripts/std-lint/allow.velt"]).std_lint,
            StdLint::All
        );
    }

    #[test]
    fn deleted_files_select_their_crate_but_nothing_to_read() {
        let s = sel(&["crates/velt_fmt/src/deleted.rs", "std/deleted.velt"]);
        assert_eq!(s.clippy, packages(&["velt_fmt"]));
        assert!(s.sized.is_empty());
    }

    #[test]
    fn a_change_under_std_or_examples_runs_the_gates_velt_fmt() {
        for path in [
            "std/encoding/json/index.velt",
            "std/README.md",
            "examples/apps/chat/src/main.velt",
            // `velt fmt` formats a package's .ts/.tsx sources too.
            "examples/apps/sigx-ssr/app/src/view.tsx",
            "examples/apps/sigx-ssr/app/src/deleted.ts",
        ] {
            let s = sel(&[path]);
            assert!(s.velt_fmt, "{path}");
            assert_eq!((&s.rustfmt, &s.clippy), (&Crates::None, &Crates::None));
            assert!(s.sized.is_empty());
        }
        for path in [
            "tests/golden/m1/hello.velt",
            "tests/golden/errors/bad.velt",
            "docs/internals/README.md",
            "stdlib.md",
            "crates/velt_fmt/examples/x.velt",
        ] {
            assert!(!sel(&[path]).velt_fmt, "{path}");
        }
    }

    #[test]
    fn the_shared_file_size_rule_lints_veltc_too() {
        let mut g = graph();
        g.dirs.insert("veltc".into(), "veltc".into());
        g.deps.insert("veltc".into(), BTreeSet::new());
        let paths = vec![FILE_SIZE_RS.to_string()];
        let s = select(&g, &paths, |_| true);
        assert_eq!(s.clippy, packages(&["veltc", "xtask"]));
        assert_eq!(s.rustfmt, packages(&["xtask"]));
    }

    #[test]
    fn the_differential_tester_is_linted_on_its_own() {
        let s = sel(&["tests/difftest/src/main.rs", "tests/difftest/README.md"]);
        assert!(s.difftest);
        assert_eq!(s.rustfmt, Crates::None);
        assert_eq!(s.clippy, Crates::None);
        assert!(s.sized.is_empty());
        assert!(!sel(&["tests/difftest/README.md"]).difftest);
    }

    #[test]
    fn unknown_crate_directories_and_other_files_select_nothing() {
        let s = sel(&[
            "crates/gone/src/lib.rs",
            "README.md",
            "crates/velt_fmt/notes.txt",
        ]);
        assert_eq!(s.clippy, Crates::None);
        assert_eq!(s.rustfmt, Crates::None);
        // The file-size rule still covers a Rust file under crates/.
        assert_eq!(s.sized, ["crates/gone/src/lib.rs"]);
    }
}
