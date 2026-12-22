//! Which checks a change needs, from the files it touches.
//!
//! The rules are conservative: a path they don't know, the build configuration, CI and the
//! tooling itself select everything. The merge queue always checks everything (on Linux, and on
//! Windows and macOS when crates/xtask/src/os.rs says so), so a rule that selects too little is
//! caught before `main`, never after.

use std::collections::BTreeSet;

use crate::c_headers;
use crate::ct_counts;
use crate::graph::Graph;
use crate::os;
use crate::package_users;
use crate::read_by_tests::READ_BY_TESTS;
use crate::sweep::{Sweep, FORMATTER_FILES, PARSER_FILES};
use crate::yardstick_gate;

#[path = "plan_rules.rs"]
mod rules;
pub(crate) use rules::*;

/// Which `veltc` tests run besides the end-to-end goldens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Veltc {
    None,
    /// Its unit tests and these integration test binaries.
    Some(BTreeSet<String>),
    All,
}

/// Which end-to-end goldens run (`tests/golden/**` and `examples/` with an `.out`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Goldens {
    None,
    /// `VELT_GOLDEN` substrings.
    Matching(BTreeSet<String>),
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// Everything runs; `reasons` says why.
    pub full: bool,
    pub reasons: Vec<String>,
    /// Rust sources changed: clippy and the doctests run.
    pub rust: bool,
    /// Packages whose tests all run (`veltc` is in [`Plan::veltc`] instead).
    pub packages: BTreeSet<String>,
    /// Every test of the workspace runs (`packages` lists them all).
    pub all_tests: bool,
    pub veltc: Veltc,
    pub goldens: Goldens,
    /// `velt fmt --check std examples packages`, and std-lint.
    pub velt_fmt: bool,
    /// Every golden's VIR, std modules loaded up front and on demand, compared
    /// (`veltc::eager_std_identity`, lazy-std.md "Loading on demand"): when what reads the
    /// sources, sema, the loader, lowering or std changes ([`VIR_IDENTITY_CRATES`]).
    pub vir_identity: bool,
    /// The code that loads std on demand changed ([`VIR_IDENTITY_CODE`]): the pull request's
    /// `golden` job compares every golden ([`Self::vir_identity_pr`]), the queue the sample
    /// ([`Self::vir_identity_queue`]), and the report suggests every golden locally too.
    pub vir_identity_all: bool,
    /// The [`OWN_CRATES`] (`tests/difftest`, `sdk/rust/velt_native`) that changed: their
    /// `cargo fmt`, clippy and unit tests.
    pub own_crates: BTreeSet<&'static str>,
    /// The VS Code extension (`editors/vscode`): `npm ci`, then `npm test` (tsc and its unit
    /// tests).
    pub vscode: bool,
    /// Why the merge queue checks Windows too; `None`: it doesn't (crates/xtask/src/os.rs).
    pub other_os: Option<String>,
    /// Why the merge queue checks macOS too; `None`: the scheduled run does
    /// ([`os::macos_reason`]).
    pub macos: Option<String>,
    /// Why the whole gate runs on Windows and macOS after the change lands on `main`; `None`:
    /// the queue or the scheduled run checks it there (crates/xtask/src/os.rs,
    /// [`os::after_merge_reason`]).
    pub after_merge: Option<String>,
    /// How velt_syntax's robustness test cuts the goldens, if it runs.
    pub sweep: Sweep,
    /// The files velt_fmt's corpus tests format, if they run.
    pub fmt_corpus: Sweep,
    /// The `every_golden_compiles_with_variables` shards (crates/veltc/tests/debug_vars.rs) check
    /// every golden, not their sample: the code describing variables changed ([`DEBUG_VARS_CODE`]).
    pub debug_vars_all: bool,
    /// The WebAssembly goldens (`veltc::wasm_goldens`, every golden built twice more and run
    /// under wasmtime: about half of the test time) run with all of `veltc`'s tests. A change
    /// runs them only when it touches WebAssembly code ([`WASM_TOO`]); a changed golden alone
    /// still runs on WebAssembly (its `veltc` tests are selected by name). The nightly run checks
    /// them in full on every OS. `--full` runs them unless `VELT_WASM_GOLDENS=skip`, which the
    /// merge queue sets from the change's plan and the checks after merging always set.
    pub wasm: bool,
    /// Why the merge queue runs the WebAssembly goldens on Windows and macOS too, when it checks
    /// them; `None`: on Linux only ([`os::wasm_host_reason`], [`Self::wasm_oses`]). `--full` (a
    /// merge train) knows no changes and runs them on Linux; the nightly runs them on every OS.
    pub wasm_host: Option<String>,
    /// `declare c` checked against C headers on every target through the pinned zig: the
    /// `c-headers` job in ci.yml (crates/xtask/src/c_headers.rs). `--full` (a dispatched run such
    /// as a merge train's, a pull request labelled `ci:full`) knows no changes, so it runs it: a
    /// gate that skipped it let a change whose own `c-headers` job was red reach `main` (#3120's
    /// Windows declarations, landed by a merge train's `--full` run). A local run turns the zig
    /// tests on only with `VELT_ZIG_TESTS=1`, whatever this says.
    pub c_headers: bool,
    /// std/crypto's constant-time check under valgrind: the `ct-counts` job in ci.yml
    /// (crates/xtask/src/ct_counts.rs). `--full` runs it, as it does `c_headers`.
    pub ct_counts: bool,
    /// The pull request's yardstick check of `velt check` and a debug build at 10k lines, base
    /// against head: the `pr-yardstick` job in ci.yml (crates/xtask/src/yardstick_gate.rs).
    /// `--full` knows no base to measure against, so it leaves it out; the nightly measures.
    pub yardstick: bool,
    /// Why Windows and macOS check everything in a train or the queue; `None`: they check the
    /// OS-sensitive subset ([`crate::os_subset::os_layer_reason`]).
    pub os_layers: Option<String>,
    /// This is that subset ([`Plan::os_subset`]): the smoke test runs, as with `--full`.
    pub os_subset: bool,
    /// The goldens and tests the change adds or edits, which the subset runs too
    /// ([`crate::os_subset::changed_tests`]).
    pub os_extra: BTreeSet<String>,
}

impl Plan {
    pub fn everything(reason: impl Into<String>) -> Plan {
        let reason = reason.into();
        Plan {
            full: true,
            other_os: Some(reason.clone()),
            macos: Some(reason.clone()),
            // Without the changes (`--full`, or git can't tell them) nobody knows which OSes the
            // queue checked: check them all again.
            after_merge: Some(reason.clone()),
            os_layers: Some(reason.clone()),
            reasons: vec![reason],
            rust: true,
            packages: BTreeSet::new(),
            all_tests: true,
            veltc: Veltc::All,
            goldens: Goldens::All,
            velt_fmt: true,
            vir_identity: true,
            // (Only a hint for a known change: without one there is nothing to tell its author.)
            vir_identity_all: false,
            own_crates: OWN_CRATES.iter().copied().collect(),
            vscode: true,
            // `--full` (the merge queue, nightly) knows no changes: the environment chooses
            // (`VELT_ROBUSTNESS`, as `cargo xtask affected` sets it for the queue).
            sweep: Sweep::Default,
            fmt_corpus: Sweep::Default,
            debug_vars_all: false,
            wasm: true,
            wasm_host: None,
            c_headers: true,
            ct_counts: true,
            yardstick: false,
            os_subset: false,
            os_extra: BTreeSet::new(),
        }
    }

    /// Everything, for a change that can't be told (no base revision, or git failed): the
    /// robustness test sweeps in full too, since the change may be the parser's.
    pub fn unknown_changes(reason: impl Into<String>) -> Plan {
        Plan {
            sweep: Sweep::Full,
            fmt_corpus: Sweep::Full,
            debug_vars_all: true,
            ..Plan::everything(reason)
        }
    }

    pub(crate) fn nothing() -> Plan {
        Plan {
            full: false,
            other_os: None,
            macos: None,
            after_merge: None,
            reasons: vec![],
            rust: false,
            packages: BTreeSet::new(),
            all_tests: false,
            veltc: Veltc::None,
            goldens: Goldens::None,
            velt_fmt: false,
            vir_identity: false,
            vir_identity_all: false,
            own_crates: BTreeSet::new(),
            vscode: false,
            sweep: Sweep::Default,
            fmt_corpus: Sweep::Default,
            debug_vars_all: false,
            wasm: false,
            wasm_host: None,
            c_headers: false,
            ct_counts: false,
            yardstick: false,
            os_layers: None,
            os_subset: false,
            os_extra: BTreeSet::new(),
        }
    }

    /// The plan for a change touching `paths` (relative, `/`-separated).
    pub fn for_paths(graph: &Graph, paths: &[String]) -> Plan {
        Plan::for_changes(graph, paths, &BTreeSet::new())
    }

    /// The plan for a change touching `paths`, where only comments changed in the Rust files
    /// `comment_only`.
    pub fn for_changes(graph: &Graph, paths: &[String], comment_only: &BTreeSet<String>) -> Plan {
        let mut plan = Plan::nothing();
        plan.sweep = Sweep::for_changes(graph, paths, comment_only, "velt_syntax", PARSER_FILES);
        plan.fmt_corpus =
            Sweep::for_changes(graph, paths, comment_only, "velt_fmt", FORMATTER_FILES);
        plan.debug_vars_all = paths
            .iter()
            .any(|p| !comment_only.contains(p) && DEBUG_VARS_CODE.contains(&p.as_str()));
        plan.vir_identity_all = paths.iter().any(|p| {
            !comment_only.contains(p)
                && (VIR_IDENTITY_CODE.iter())
                    .any(|c| p == c || c.ends_with('/') && p.starts_with(c))
        });
        plan.vir_identity = plan.vir_identity_all;
        plan.wasm = paths.iter().any(|p| is_wasm(p));
        plan.c_headers = paths
            .iter()
            .any(|p| !comment_only.contains(p) && c_headers::depends_on(p));
        plan.ct_counts = paths
            .iter()
            .any(|p| !comment_only.contains(p) && ct_counts::depends_on(p));
        plan.yardstick = paths
            .iter()
            .any(|p| !comment_only.contains(p) && yardstick_gate::depends_on(p));
        let mut changed_crates = BTreeSet::new();
        let mut comment_crates = BTreeSet::new();
        let code: Vec<String> = paths
            .iter()
            .filter(|p| !comment_only.contains(*p))
            .cloned()
            .collect();
        for path in paths {
            match classify(graph, path) {
                Effect::Everything => {
                    let everything = Plan::everything(format!("{path} changed"));
                    return Plan {
                        sweep: plan.sweep,
                        fmt_corpus: plan.fmt_corpus,
                        debug_vars_all: plan.debug_vars_all,
                        vir_identity_all: plan.vir_identity_all,
                        macos: os::macos_reason(&code),
                        after_merge: os::after_merge_reason(paths),
                        // The WebAssembly goldens stay with the nightly unless the change builds
                        // WebAssembly or changes the toolchain: a lockfile, CI or script change
                        // alone doesn't need them in the queue (about half the test time).
                        wasm: plan.wasm || paths.iter().any(|p| changes_toolchain(p)),
                        wasm_host: os::wasm_host_reason(&code),
                        c_headers: plan.c_headers,
                        ct_counts: plan.ct_counts,
                        yardstick: plan.yardstick,
                        os_layers: crate::os_subset::os_layer_reason(graph, &code),
                        ..everything
                    };
                }
                Effect::Nothing => {}
                Effect::OwnCrate(dir) => {
                    plan.reasons
                        .push(format!("{path}: the crate {dir}, outside the workspace"));
                    plan.own_crates.insert(dir);
                }
                Effect::Vscode => {
                    plan.reasons.push(format!("{path}: the VS Code extension"));
                    plan.vscode = true;
                }
                Effect::Crate(name) if comment_only.contains(path) => {
                    comment_crates.insert(name);
                }
                Effect::Crate(name) => {
                    changed_crates.insert(name);
                }
                Effect::Std => {
                    plan.reasons.push(format!(
                        "{path}: the standard library is read by every test"
                    ));
                    plan.all_tests(graph);
                    plan.goldens = Goldens::All;
                    plan.velt_fmt = true;
                    plan.vir_identity = true;
                    // A std file a crate's own tests read (`READ_BY_TESTS`).
                    for (prefix, packages, _) in READ_BY_TESTS {
                        if path == *prefix || (prefix.ends_with('/') && path.starts_with(prefix)) {
                            plan.packages.extend(packages.iter().map(|p| p.to_string()));
                        }
                    }
                }
                Effect::ReadByTests(packages, binaries) => {
                    plan.reasons.push(format!("{path}: read by tests"));
                    plan.packages.extend(packages.iter().map(|p| p.to_string()));
                    plan.add_veltc(binaries);
                    if let Some(filter) = golden_filter(path) {
                        plan.add_golden(filter);
                    }
                    // (std's white-box tests too: formatted and linted with std.)
                    if ["examples/", "packages/", "std/"]
                        .iter()
                        .any(|d| path.starts_with(d))
                    {
                        plan.velt_fmt = true;
                    }
                    if let Some(users) = package_users::of_path(path) {
                        plan.add_veltc(users.binaries);
                        for dir in users.goldens {
                            plan.add_golden(dir.to_string());
                        }
                    }
                }
            }
        }
        plan.add_crates(graph, &changed_crates);
        plan.add_comment_crates(
            &comment_crates
                .difference(&changed_crates)
                .cloned()
                .collect(),
        );
        plan.add_source_readers(&changed_crates.union(&comment_crates).cloned().collect());
        plan.other_os = os::other_os_reason(graph, &code, plan.full);
        plan.macos = os::macos_reason(&code);
        plan.wasm_host = os::wasm_host_reason(&code);
        plan.after_merge = os::after_merge_reason(paths);
        plan.os_layers = crate::os_subset::os_layer_reason(graph, &code);
        plan
    }

    /// The runners among `oses` (the merge queue's, Linux first) that run the WebAssembly
    /// goldens there: none when they don't run ([`Self::wasm`]), else Linux, and the other OSes
    /// the queue checks only for a change to WebAssembly's host side ([`Self::wasm_host`]): the
    /// module is the same everywhere, so Linux checks it, and the nightly every OS. Before
    /// 2026-11-24 every OS the queue checked ran them, and a train's 4 macOS shards waited hours
    /// for the 5 macOS runners.
    pub fn wasm_oses<'a>(&self, oses: &[&'a str]) -> Vec<&'a str> {
        let host = self.wasm_host.is_some();
        (oses.iter().copied())
            .filter(|os| self.wasm && (*os == "ubuntu-latest" || host))
            .collect()
    }

    fn all_tests(&mut self, graph: &Graph) {
        let all = graph.deps.keys().filter(|p| *p != "veltc").cloned();
        self.packages.extend(all);
        self.all_tests = true;
        self.veltc = Veltc::All;
    }

    fn add_veltc(&mut self, binaries: &[&str]) {
        match &mut self.veltc {
            Veltc::All => {}
            Veltc::Some(set) => set.extend(binaries.iter().map(|b| b.to_string())),
            Veltc::None => {
                self.veltc = Veltc::Some(binaries.iter().map(|b| b.to_string()).collect());
            }
        }
    }

    fn add_golden(&mut self, filter: String) {
        match &mut self.goldens {
            Goldens::All => {}
            Goldens::Matching(set) => {
                set.insert(filter);
            }
            Goldens::None => self.goldens = Goldens::Matching(BTreeSet::from([filter])),
        }
    }

    /// Crates changed directly: they, their dependents, and what the rules above add.
    fn add_crates(&mut self, graph: &Graph, changed: &BTreeSet<String>) {
        if changed.is_empty() {
            return;
        }
        self.rust = true;
        let affected = graph.with_dependents(changed);
        self.reasons.push(format!(
            "crates changed: {} (with dependents: {})",
            join(changed),
            join(&affected)
        ));
        for name in &affected {
            if name != "veltc" {
                self.packages.insert(name.clone());
            }
        }
        if affected.contains("velt_fmt") {
            self.velt_fmt = true;
        }
        self.vir_identity |= VIR_IDENTITY_CRATES.iter().any(|c| changed.contains(*c));
        let tooling = |name: &str| TOOLING.iter().find(|(t, _)| *t == name);
        // A pipeline crate (or one the rules don't know) changes compiled programs.
        let pipeline = changed
            .iter()
            .any(|c| PIPELINE.contains(&c.as_str()) || tooling(c).is_none());
        if pipeline {
            self.veltc = Veltc::All;
            self.goldens = Goldens::All;
            self.velt_fmt = true;
            return;
        }
        for name in &affected {
            if let Some((_, binaries)) = tooling(name) {
                self.add_veltc(binaries);
            }
            if GOLDENS_TOO.contains(&name.as_str()) {
                self.goldens = Goldens::All;
            }
        }
        if affected.contains("veltc") {
            self.add_veltc(&[]);
        }
    }

    /// Crates where only comments changed: no compiled code changed, so no dependent's tests,
    /// goldens or other OSes. The comments are still checked (rustfmt, clippy's documentation
    /// lints, the doctests), and so are the crate's own tests (some read its sources) and the
    /// file-size rule (`standards`).
    fn add_comment_crates(&mut self, crates: &BTreeSet<String>) {
        if crates.is_empty() {
            return;
        }
        self.rust = true;
        self.reasons
            .push(format!("only comments changed in: {}", join(crates)));
        for name in crates {
            if name != "veltc" {
                self.packages.insert(name.clone());
            }
        }
        self.add_veltc(&[]);
    }

    /// The packages that compile or read the changed crates' sources ([`SHARED_SOURCES`]).
    fn add_source_readers(&mut self, changed: &BTreeSet<String>) {
        for (name, readers) in SHARED_SOURCES {
            if changed.contains(*name) && !self.all_tests {
                self.reasons.push(format!(
                    "{name}'s sources are also used by: {}",
                    readers.join(", ")
                ));
                self.packages.extend(readers.iter().map(|r| r.to_string()));
            }
        }
    }

    /// Anything to build and test at all?
    pub fn has_tests(&self) -> bool {
        !self.packages.is_empty() || self.veltc != Veltc::None
    }

    pub fn needs_build(&self) -> bool {
        self.has_tests() || self.goldens != Goldens::None || self.velt_fmt
    }

    /// The nextest filterset of the tests to run (never the goldens, which run on their own).
    pub fn filterset(&self) -> Option<String> {
        let mut excluded = "binary_id(veltc::golden)".to_string();
        if self.veltc == Veltc::All && !self.wasm {
            excluded.push_str(" - binary_id(veltc::wasm_goldens)");
        }
        if self.all_tests {
            return Some(format!("all() - {excluded}"));
        }
        let mut parts: Vec<String> = self
            .packages
            .iter()
            .map(|p| format!("package({p})"))
            .collect();
        match &self.veltc {
            Veltc::None => {}
            Veltc::All => parts.push("package(veltc)".into()),
            Veltc::Some(binaries) => {
                let mut kinds = vec!["kind(lib)".to_string(), "kind(bin)".to_string()];
                kinds.extend(binaries.iter().map(|b| format!("binary({b})")));
                parts.push(format!("(package(veltc) & ({}))", kinds.join(" | ")));
            }
        }
        if parts.is_empty() {
            return None;
        }
        // The tests that compare the repository's files with lists (which tests use a package,
        // file sizes, budgets) run with any others: a file added anywhere can break one, and no
        // changed crate says so (a new test naming a package broke a merge train of ten that
        // way). They take under a minute. The other OSes' subset leaves them to Linux.
        if !self.os_subset {
            parts.extend(REPOSITORY_TESTS.iter().map(|t| t.to_string()));
        }
        Some(format!("({}) - {excluded}", parts.join(" | ")))
    }

    /// Whether the WebAssembly goldens (`veltc::wasm_goldens`) run.
    /// Leaves the WebAssembly goldens out of the tests: another job runs them
    /// (`VELT_WASM_GOLDENS=skip`).
    pub fn skip_wasm_goldens(&mut self) {
        self.wasm = false;
        if let Veltc::Some(binaries) = &mut self.veltc {
            binaries.remove("wasm_goldens");
        }
    }

    pub fn wasm_goldens(&self) -> bool {
        match &self.veltc {
            Veltc::All => self.wasm,
            Veltc::Some(binaries) => binaries.contains("wasm_goldens"),
            Veltc::None => false,
        }
    }

    /// `VELT_GOLDEN` for the goldens (and the WebAssembly goldens): `None` for all of them.
    pub fn golden_env(&self) -> Option<String> {
        match &self.goldens {
            Goldens::Matching(filters) => {
                Some(filters.iter().cloned().collect::<Vec<_>>().join(","))
            }
            _ => None,
        }
    }

    /// `VELT_VIR_IDENTITY` for the merge queue and merge trains, which run `--full` and so know no
    /// changes: the sample (`sample`, one golden in 8 chosen by a hash of its name,
    /// crates/veltc/tests/eager_std_identity.rs) whenever [`Self::vir_identity`], even for the code
    /// loading std on demand ([`Self::vir_identity_all`]), and nothing (`skip`) otherwise. Every
    /// golden (`all`) only in the nightly gate on Linux, which sets it itself, and in the pull
    /// request of such a change ([`Self::vir_identity_pr`]): a train of ten pull
    /// requests nearly always touches `std/lang/hooks/` or the loader, and the whole comparison
    /// took 11 to 20 minutes of each Windows golden shard and 30 of the Windows job after merging
    /// (2026-11-23). It compares the order std loads in, which doesn't depend on the OS.
    pub fn vir_identity_queue(&self) -> &'static str {
        if self.vir_identity {
            "sample"
        } else {
            "skip"
        }
    }

    /// `VELT_VIR_IDENTITY` for a pull request's `golden` job, whose plan knows its changes and
    /// which runs on Linux only: every golden (`all`) when the change touches the code loading std
    /// on demand ([`Self::vir_identity_all`]), as the queue no longer does; otherwise as
    /// [`Self::vir_identity_queue`].
    pub fn vir_identity_pr(&self) -> &'static str {
        if self.vir_identity && self.vir_identity_all {
            "all"
        } else {
            self.vir_identity_queue()
        }
    }

    /// The environment variables that tell velt_syntax's robustness test how to cut the goldens
    /// (crates/velt_syntax/tests/robustness.rs) and velt_fmt's corpus tests what to format
    /// (crates/velt_fmt/tests/common/mod.rs); none for their defaults, so a `VELT_ROBUSTNESS` set by
    /// the caller (nightly, the merge queue) stays.
    pub fn sweep_env(&self) -> Vec<(&'static str, String)> {
        let mut env = self
            .sweep
            .env("VELT_ROBUSTNESS", "VELT_ROBUSTNESS_FILES", true);
        env.extend(
            self.fmt_corpus
                .env("VELT_FMT_CORPUS", "VELT_FMT_CORPUS_FILES", false),
        );
        if self.debug_vars_all {
            env.push(("VELT_DEBUG_VARS", "all".to_string()));
        }
        env
    }

    pub fn describe(&self) -> String {
        let mut out = String::new();
        let mode = if self.full {
            "everything"
        } else {
            "selected checks"
        };
        out.push_str(&format!("plan: {mode}\n"));
        for r in &self.reasons {
            out.push_str(&format!("  - {r}\n"));
        }
        let yes = |b: bool| if b { "yes" } else { "no" };
        out.push_str(&format!("  clippy + doctests: {}\n", yes(self.rust)));
        let tests = self.filterset().unwrap_or_else(|| "none".into());
        out.push_str(&format!("  tests (nextest filterset): {tests}\n"));
        let goldens = match &self.goldens {
            Goldens::None => "none".to_string(),
            Goldens::All => "all".to_string(),
            Goldens::Matching(_) => {
                format!("VELT_GOLDEN={}", self.golden_env().unwrap_or_default())
            }
        };
        out.push_str(&format!("  goldens: {goldens}\n"));
        let wasm = match &self.veltc {
            Veltc::All if !self.wasm => "no (nightly; no WebAssembly code changed)",
            _ if self.wasm_goldens() => "yes",
            _ => "no",
        };
        out.push_str(&format!("  WebAssembly goldens: {wasm}\n"));
        out.push_str(&format!(
            "  C headers through zig: {}\n",
            yes(self.c_headers)
        ));
        out.push_str(&format!(
            "  constant time under valgrind: {}\n",
            yes(self.ct_counts)
        ));
        out.push_str(&format!(
            "  yardstick, base against head: {}\n",
            yes(self.yardstick)
        ));
        out.push_str(&format!(
            "  parser robustness sweep: {}\n",
            self.sweep.describe(
                "a sample of every golden",
                "every character of every golden (VELT_ROBUSTNESS=full)"
            )
        ));
        out.push_str(&format!(
            "  formatter corpus: {}\n",
            self.fmt_corpus.describe("every file", "every file")
        ));
        out.push_str(&format!(
            "  goldens with variables described: {}\n",
            if self.debug_vars_all {
                "all"
            } else {
                "a sample"
            }
        ));
        out.push_str(&format!(
            "  velt fmt --check std examples packages: {}\n",
            yes(self.velt_fmt)
        ));
        out.push_str(&format!(
            "  VIR identity, std loaded up front and on demand: {}\n",
            match (self.vir_identity, self.vir_identity_all) {
                (false, _) => "no",
                (true, false) => "yes, one golden in 8 (VELT_VIR_IDENTITY=all: every golden)",
                (true, true) => {
                    "yes, the code loading std on demand changed: every golden in the pull \
                     request's golden job, one golden in 8 here and in the merge queue (run \
                     every golden before pushing: VELT_VIR_IDENTITY=all)"
                }
            }
        ));
        for dir in OWN_CRATES {
            out.push_str(&format!(
                "  {} (fmt, clippy, unit tests): {}\n",
                dir.trim_end_matches('/'),
                yes(self.own_crates.contains(dir))
            ));
        }
        out.push_str(&format!(
            "  editors/vscode (npm ci, npm test): {}\n",
            yes(self.vscode)
        ));
        let windows = match &self.other_os {
            Some(reason) => format!(", Windows ({reason})"),
            None => String::new(),
        };
        let macos = match &self.macos {
            Some(reason) => format!(", macOS ({reason})"),
            None => "; no macOS (nothing that differs there changed: the scheduled run)".into(),
        };
        out.push_str(&format!("  merge queue OSes: Linux{windows}{macos}\n"));
        if self.wasm {
            let others = match &self.wasm_host {
                Some(reason) => format!(" and the other OSes it checks ({reason})"),
                None => " only (the nightly runs every OS)".into(),
            };
            out.push_str(&format!(
                "  WebAssembly goldens in the queue: Linux{others}\n"
            ));
        }
        let after = match &self.after_merge {
            Some(reason) => format!("Windows, macOS ({reason})"),
            None => "none (the scheduled run checks Windows and macOS)".into(),
        };
        out.push_str(&format!("  whole gate after merging, on main: {after}\n"));
        out
    }
}

/// The tests, as nextest filters, that read files all over the repository ([`Plan::filterset`]).
const REPOSITORY_TESTS: &[&str] = &["package(xtask)", "binary_id(veltc::standards)"];

enum Effect {
    Everything,
    Nothing,
    /// One of the [`OWN_CRATES`].
    OwnCrate(&'static str),
    /// The VS Code extension's sources and tests (`editors/vscode/`, other than the templates the
    /// `debugger` test reads).
    Vscode,
    Crate(String),
    Std,
    ReadByTests(&'static [&'static str], &'static [&'static str]),
}

fn classify(graph: &Graph, path: &str) -> Effect {
    let under =
        |prefix: &str| path == prefix || (prefix.ends_with('/') && path.starts_with(prefix));
    if EVERYTHING.iter().any(|p| under(p)) {
        return Effect::Everything;
    }
    if NOTHING.iter().any(|p| under(p)) {
        return Effect::Nothing;
    }
    if let Some(rest) = path.strip_prefix("crates/") {
        let (dir, file) = rest.split_once('/').unwrap_or((rest, ""));
        // A manifest can change features, which reach every crate through unification.
        return match graph.dirs.get(dir) {
            Some(name) if file != "Cargo.toml" => Effect::Crate(name.clone()),
            _ => Effect::Everything,
        };
    }
    // std's white-box tests (`std/<module>/<name>.test.velt`) change no program but their own:
    // `std_tests` runs them (`velt test std/`).
    if path.starts_with("std/") && path.ends_with(".test.velt") {
        return Effect::ReadByTests(&[], &["std_tests"]);
    }
    if path.starts_with("std/") {
        return Effect::Std;
    }
    if let Some(dir) = OWN_CRATES.iter().find(|d| under(d)) {
        return Effect::OwnCrate(dir);
    }
    for (prefix, packages, binaries) in READ_BY_TESTS {
        if under(prefix) {
            return Effect::ReadByTests(packages, binaries);
        }
    }
    // The internals docs (the user docs are on the website).
    if path.starts_with("docs/") {
        return Effect::Nothing;
    }
    if under(VSCODE) {
        return Effect::Vscode;
    }
    if path.starts_with("editors/") {
        return Effect::Nothing;
    }
    Effect::Everything
}

/// Whether `path` changes the Rust toolchain or its configuration, which can break the
/// WebAssembly build on its own.
fn changes_toolchain(path: &str) -> bool {
    path == "rust-toolchain.toml" || path.starts_with(".cargo/")
}

/// Whether `path` builds WebAssembly: `wasm` or `wasi` in its path, a std file of a JS host
/// (`std/**/js.velt`, `std/**/*_js.velt`: `#name`s' `js` variants), or [`WASM_TOO`].
fn is_wasm(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let js = p.starts_with("std/") && (p.ends_with("/js.velt") || p.ends_with("_js.velt"));
    p.contains("wasm") || p.contains("wasi") || js || WASM_TOO.contains(&path)
}

/// The `VELT_GOLDEN` substring that selects the goldens a changed file belongs to.
///
/// A program sits directly in a category directory (`tests/golden/lang/`) or in its `errors/`:
/// `tests/golden/lang/foo.out` → `tests/golden/lang/foo.` (that program). Anything else is
/// shared (a `_helper.velt`, a `_dir/` module, a package directory, a `.pending` marker) and may
/// be imported from anywhere in the category: → `tests/golden/lang/`.
fn golden_filter(path: &str) -> Option<String> {
    if let Some(rest) = path.strip_prefix("examples/") {
        return Some(match rest.split_once('/') {
            Some((dir, _)) => format!("examples/{dir}/"),
            None => format!("examples/{}", program_prefix(rest)),
        });
    }
    let rest = path.strip_prefix("tests/golden/")?;
    let Some((dir, file)) = rest.rsplit_once('/') else {
        return Some("tests/golden/".into());
    };
    let dirs: Vec<&str> = dir.split('/').collect();
    let category = dirs[0];
    let program_dir = dirs.len() == 1 || (dirs.len() == 2 && dirs[1] == "errors");
    if !program_dir || file.starts_with('_') || file.starts_with('.') {
        return Some(format!("tests/golden/{category}/"));
    }
    Some(format!("tests/golden/{dir}/{}", program_prefix(file)))
}

/// `foo.velt`, `foo.out`, `foo.err`... → `foo.` (matches `foo.velt`, not `foo_bar.velt`).
fn program_prefix(file: &str) -> String {
    match file.split_once('.') {
        Some((stem, _)) => format!("{stem}."),
        None => file.to_string(),
    }
}

fn join(set: &BTreeSet<String>) -> String {
    set.iter().cloned().collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;

/// The plans of the changes whose breakage reached a merge train (2026-12-07).
#[cfg(test)]
#[path = "plan_cases_tests.rs"]
mod cases_tests;
