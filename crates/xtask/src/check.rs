//! The quality gate: the steps a [`Plan`] needs, in order, timed. One implementation for every
//! OS, for local runs and for CI (which runs the parts as parallel jobs).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::changed_first::write_nextest_config;
use crate::doctests;
use crate::golden_archive::{self, Manifest, MANIFEST};
use crate::graph::Graph;
use crate::junit;
use crate::plan::{Goldens, Plan};
use halves::Half;

mod archive;
mod halves;
mod shard;
mod test_archive;

/// The parts of the gate to run: `all`, or a comma-separated list of `lint` (`cargo fmt`,
/// clippy), `test` (build, unit and integration tests, doctests, `velt fmt --check`, the VS Code
/// extension's `npm test`, smoke test), `golden` (the end-to-end goldens, and the VIR identity,
/// which builds every golden too: in CI the golden job, or the golden shards, finish well before
/// the test job, so it runs there instead of after the unit tests), `wasm` (the
/// WebAssembly goldens alone, which `test` otherwise runs with veltc's other tests; the merge
/// queue and the nightly run them in parallel shards of their own) and `identity` (the VIR
/// identity alone, which a pull request comparing every golden runs in shards of its own, beside
/// the goldens': `golden` then runs with `VELT_VIR_IDENTITY=skip`). `all` is the first three.
/// `test` is `nextest` (the unit and integration tests) and `steps` (its other steps), which the
/// merge queue runs in jobs of their own ([`crate::queue_checks`]); `unit` and `integration` are
/// the two halves of `nextest` (check/halves.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parts {
    lint: bool,
    test: bool,
    golden: bool,
    wasm: bool,
    identity: bool,
    steps: bool,
    /// Which tests `test` stands for.
    half: Half,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Lint,
    /// The unit and integration tests.
    Test,
    /// What `--part test` runs besides them: doctests, the unit tests of the crates outside the
    /// workspace, the VS Code extension, `velt fmt --check`, std-lint and the smoke test.
    Steps,
    Golden,
    Wasm,
    Identity,
}

impl Parts {
    pub fn parse(s: &str) -> Result<Parts, String> {
        if s == "all" {
            return Ok(Parts {
                lint: true,
                test: true,
                golden: true,
                wasm: false,
                identity: false,
                steps: true,
                half: Half::Both,
            });
        }
        let mut parts = Parts {
            lint: false,
            test: false,
            golden: false,
            wasm: false,
            identity: false,
            steps: false,
            half: Half::Both,
        };
        let names: Vec<&str> = s.split(',').map(str::trim).collect();
        for name in &names {
            let name = *name;
            match name {
                "lint" => parts.lint = true,
                "test" => (parts.test, parts.steps) = (true, true),
                "nextest" => parts.test = true,
                "unit" => (parts.test, parts.half) = (true, Half::Unit),
                "integration" => (parts.test, parts.half) = (true, Half::Integration),
                "steps" => parts.steps = true,
                "golden" => parts.golden = true,
                "wasm" => parts.wasm = true,
                "identity" => parts.identity = true,
                _ => return Err(format!("unknown part `{name}`")),
            }
        }
        if parts.half != Half::Both && names.len() > 1 {
            return Err("`unit` and `integration` run alone (both: `nextest`)".into());
        }
        if parts.test && parts.wasm {
            return Err("`--part test` runs the WebAssembly goldens itself: drop `wasm`".into());
        }
        if parts.golden && parts.identity {
            return Err("`--part golden` runs the VIR identity itself: drop `identity`".into());
        }
        Ok(parts)
    }

    /// The parts `--pack` and `--archive` take: `nextest` alone, or only `golden`, `wasm` and
    /// `identity`, at least one of them.
    pub fn packable(self) -> bool {
        let goldens = self.golden || self.wasm || self.identity;
        !self.lint && !self.steps && self.test != goldens
    }

    fn has(self, part: Part) -> bool {
        match part {
            Part::Lint => self.lint,
            Part::Test => self.test,
            Part::Steps => self.steps,
            Part::Golden => self.golden,
            Part::Wasm => self.wasm,
            Part::Identity => self.identity,
        }
    }
}

pub struct Options {
    pub parts: Parts,
    /// `VELT_GOLDEN_MODES`: `debug`, `release`, or both (`None`).
    pub golden_modes: Option<String>,
    pub smoke: bool,
    /// `--pack <file>`: build what the goldens (or the tests) run and pack it into this file
    /// (relative to the repository root) instead of running them (see [`golden_archive`] and
    /// check/test_archive.rs).
    pub pack: Option<String>,
    /// `--archive <file>`: run them from this file (made by `--pack`) without building.
    pub archive: Option<String>,
    /// Print the commands instead of running them.
    pub dry_run: bool,
    /// The revision the change is checked against (`--base`, else origin/main or main): an
    /// allow-list entry of std-lint it lacks fails.
    pub base: Option<String>,
}

struct Gate<'a> {
    root: &'a Path,
    dry_run: bool,
    timings: Vec<(String, u64)>,
}

pub fn run(root: &Path, graph: &Graph, plan: &Plan, opts: &Options) -> Result<(), String> {
    let mut gate = Gate {
        root,
        dry_run: opts.dry_run,
        timings: vec![],
    };
    crate::old_extension::check(root)?;
    let ws = workspace_args();
    // The build leaves this running binary alone (rebuilding it fails on Windows); clippy and
    // the tests only build `xtask`'s check data and test harness, not the binary.
    let mut build_ws = ws.clone();
    build_ws.extend(["--exclude".into(), "xtask".into()]);
    let part = opts.parts;
    // `VELT_TEST_SHARD`: one of the queue's or the after-merge gate's test shards (check/shard.rs).
    let test_shard = match part.has(Part::Test) {
        true => shard::from_env()?,
        false => None,
    };
    let steps = part.has(Part::Steps) && shard::runs_the_other_steps(test_shard);
    if part.has(Part::Lint) {
        gate.step(
            "cargo fmt --check",
            &mut cargo(&["fmt", "--all", "--check"]),
        )?;
        gate.timing_lint()?;
    }
    let goldens = part.has(Part::Golden) && plan.goldens != Goldens::None;
    let wasm = part.has(Part::Wasm) && plan.wasm_goldens();
    let identity = (part.has(Part::Golden) || part.has(Part::Identity)) && plan.vir_identity;
    if !opts.dry_run {
        crate::zig::provide(root, plan, part.has(Part::Test), goldens)?;
    }
    if let (true, Some(file)) = (part.has(Part::Test), &opts.pack) {
        gate.pack_tests(plan, &ws, file, part.half)?;
        gate.summary();
        return Ok(());
    }
    let build = opts.archive.is_none()
        && (((part.has(Part::Test) || steps) && plan.needs_build()) || goldens || wasm || identity);
    if build {
        // Every later step reuses this build: the same packages and targets resolve the same
        // features, so nothing compiles twice below. Any test target makes
        // cargo resolve the dev-dependencies' features too, so the goldens alone (the libraries,
        // `velt`, the runtimes and the golden test) resolve like `--all-targets`.
        let mut b = cargo(&["build"]);
        b.args(&build_ws);
        if part.has(Part::Test) && part.half == Half::Both {
            b.arg("--all-targets");
        } else {
            b.args(["--lib", "--bins"]);
            let tests = [
                (goldens || steps, "golden"),
                (wasm, "wasm_goldens"),
                (identity, IDENTITY_TEST),
            ];
            for (selected, test) in tests {
                if selected {
                    b.args(["--test", test]);
                }
            }
        }
        gate.step("build", &mut b)?;
    }
    if part.has(Part::Lint) && plan.rust {
        let mut clippy = cargo(&["clippy"]);
        clippy
            .args(&ws)
            .args(["--all-targets", "--", "-D", "warnings"]);
        gate.step("clippy", &mut clippy)?;
    }
    if part.has(Part::Lint) {
        for dir in &plan.own_crates {
            gate.own_crate_lint(dir)?;
        }
    }
    if part.has(Part::Test) {
        gate.tests(plan, &ws, part.half, test_shard, opts.archive.as_deref())?;
    }
    if steps {
        gate.doctests(plan, graph)?;
        for dir in &plan.own_crates {
            let mut tests = cargo(&["test"]);
            tests.arg("--manifest-path").arg(own_manifest(root, dir));
            gate.step(
                &format!("{} unit tests", dir.trim_end_matches('/')),
                &mut tests,
            )?;
        }
    }
    if let Some(file) = &opts.pack {
        if !goldens && !wasm && !identity {
            return Err("--pack: the plan selects no goldens, so there is nothing to pack".into());
        }
        gate.pack(&ws, file, goldens, wasm, identity)?;
    } else if goldens || wasm || identity {
        let manifest = match &opts.archive {
            Some(file) => Some(gate.unpack(file)?),
            None => None,
        };
        if goldens {
            let mut bundles = crate::zig::bundle_builds(root, plan).into_iter();
            bundles.try_for_each(|(name, mut build)| gate.step(&name, &mut build))?;
            let test = archived(&manifest, |m| m.test.clone(), "golden")?;
            let golden = || golden_test(root, &ws, test.as_deref());
            let mut goldens = golden();
            if let Some(path) = path_with_rust_lld(root) {
                goldens.env("PATH", path);
            }
            if let Some(filter) = plan.golden_env() {
                let (var, value) = crate::os_subset::golden_filter(root, &filter)?;
                // The other one, if the environment has it, would widen the selection.
                goldens
                    .env_remove("VELT_GOLDEN")
                    .env_remove("VELT_GOLDEN_FILE");
                goldens.env(var, value);
            }
            if let Some(modes) = &opts.golden_modes {
                goldens.env("VELT_GOLDEN_MODES", modes);
            }
            let modes = opts.golden_modes.as_deref().unwrap_or("debug + release");
            gate.step(&format!("goldens ({modes})"), &mut goldens)?;
            let modes = opts.golden_modes.as_deref();
            // The subset's own selection is too big for a second run: the usual few.
            let linked = plan.golden_env().filter(|_| !plan.os_subset);
            gate.bundled_linker_goldens(golden(), linked, modes)?;
        }
        if wasm {
            let test = archived(&manifest, |m| m.wasm.clone(), "wasm")?;
            gate.wasm_goldens(&ws, test.as_deref(), plan.golden_env())?;
        }
        if identity {
            let test = archived(&manifest, |m| m.identity.clone(), "golden")?;
            let mut identity = vir_identity_test(root, &ws, test.as_deref());
            let which = match std::env::var("VELT_VIR_IDENTITY").as_deref() {
                Ok("all") => "every golden",
                _ => "one golden in 8",
            };
            let name = match std::env::var("VELT_GOLDEN_SHARD") {
                Ok(shard) => {
                    format!("VIR identity (std up front, std on demand), {which}, shard {shard}")
                }
                Err(_) => format!("VIR identity (std up front, std on demand), {which}"),
            };
            gate.step(&name, &mut identity)?;
        }
    }
    if steps && plan.vscode {
        gate.vscode()?;
    }
    if steps && plan.velt_fmt {
        let velt = target_dir(root).join("debug").join(exe("velt"));
        let mut fmt = Command::new(&velt);
        fmt.args(["fmt", "--check", "std", "examples", "packages"]);
        gate.step("velt fmt --check (std, examples, packages)", &mut fmt)?;
        // The std layout and quality rules (docs/internals/design/std-layout.md §2, §6). With
        // the base revision, an allow-list entry it lacks fails: the lists only shrink.
        let mut lint = Command::new(&velt);
        lint.current_dir(root)
            .args(["run", "scripts/std-lint/main.velt"]);
        if let Some(base) = &opts.base {
            lint.args(["--", "--base", base]);
        }
        gate.step("std-lint", &mut lint)?;
    }
    if steps && (plan.full || plan.os_subset) && opts.smoke && !cfg!(windows) {
        let velt = target_dir(root).join("debug/velt");
        let mut smoke = Command::new("sh");
        smoke.arg("scripts/smoke.sh").arg(velt);
        gate.step("smoke (doctor, new/run, HTTP)", &mut smoke)?;
    }
    gate.summary();
    Ok(())
}

/// The test binary `pick` names in the archive's manifest, if the run is from an archive; an
/// error if the archive was packed without `--part <part>`.
fn archived(
    manifest: &Option<Manifest>,
    pick: impl Fn(&Manifest) -> Option<String>,
    part: &str,
) -> Result<Option<String>, String> {
    match manifest {
        None => Ok(None),
        Some(m) => pick(m).map(Some).ok_or_else(|| {
            format!("the archive has no test binary for `--part {part}` (pack it with that part)")
        }),
    }
}

/// veltc's golden test: through cargo, or the binary `test` (relative to `root`) from an archive.
/// `VELT_GOLDEN_SHARD` passes through from the environment.
fn golden_test(root: &Path, ws: &[String], test: Option<&str>) -> Command {
    let mut c = match test {
        Some(test) => Command::new(root.join(test)),
        None => {
            // `--workspace` resolves like the build above (`-p veltc` would compile velt_opt and
            // veltc again); `--exact golden` leaves velt_syntax's parser goldens to the tests.
            let mut c = cargo(&["test"]);
            c.args(ws).args(["--test", "golden", "--"]);
            c
        }
    };
    c.args(["--nocapture", "--exact", "golden"]);
    c
}

/// veltc's test of the VIR identity (crates/veltc/tests/eager_std_identity.rs).
const IDENTITY_TEST: &str = "eager_std_identity";

/// The VIR identity's long tests (the sample of the goldens, or every golden with
/// `VELT_VIR_IDENTITY=all`, built with std loaded up front and on demand, and with and without
/// error-set variables): through cargo, or the binary `test` (relative to `root`) from an archive.
/// `VELT_VIR_IDENTITY` and `VELT_GOLDEN_SHARD` pass through from the environment.
fn vir_identity_test(root: &Path, ws: &[String], test: Option<&str>) -> Command {
    let mut c = match test {
        Some(test) => Command::new(root.join(test)),
        None => {
            let mut c = cargo(&["test"]);
            c.args(ws).args(["--test", IDENTITY_TEST, "--"]);
            c
        }
    };
    c.args(["--ignored", "--nocapture"]);
    c
}

/// The goldens [`Gate::bundled_linker_goldens`] runs when all of them are selected.
const BUNDLED_LINKER_GOLDENS: &str = "m1/,m2/,m3/,m4/,async_dispatch/";

impl Gate<'_> {
    /// Some goldens again, linked with the bundled linker (`velt_link::bundled`: a link kit for
    /// the host, written into `target/lib/targets/<host>` and removed afterwards, with the Rust
    /// toolchain's `rust-lld`), so every OS the gate runs on checks it.
    fn bundled_linker_goldens(
        &mut self,
        mut goldens: Command,
        selected: Option<String>,
        modes: Option<&str>,
    ) -> Result<(), String> {
        let host = host_triple()?;
        let kit = target_dir(self.root)
            .join("lib")
            .join("targets")
            .join(&host);
        let velt_kit = target_dir(self.root).join("debug").join(exe("velt-kit"));
        let mut build = Command::new(&velt_kit);
        build.args(["build", "--target", &host, "--out"]).arg(&kit);
        let result = self
            .step("link kit for the bundled linker", &mut build)
            .and_then(|()| {
                goldens.env("VELT_LINKER", "bundled");
                goldens.env(
                    "VELT_GOLDEN",
                    selected.unwrap_or_else(|| BUNDLED_LINKER_GOLDENS.into()),
                );
                if let Some(modes) = modes {
                    goldens.env("VELT_GOLDEN_MODES", modes);
                }
                self.step("goldens (bundled linker)", &mut goldens)
            });
        // Without the kit, later builds in this checkout link with the system linker again.
        if !self.dry_run {
            let _ = std::fs::remove_dir_all(&kit);
        }
        result
    }

    /// The WebAssembly goldens (crates/veltc/tests/wasm_goldens.rs): through cargo, or the test
    /// binary `test` (relative to the root) from an archive, whose runtimes are prebuilt.
    /// `VELT_WASM_SHARD=<i>/<n>` runs the tests of shard `i` ([`golden_archive::shard_tests`]).
    fn wasm_goldens(
        &mut self,
        ws: &[String],
        test: Option<&str>,
        selected: Option<String>,
    ) -> Result<(), String> {
        let root = self.root;
        let command = || {
            let mut c = match test {
                Some(test) => Command::new(root.join(test)),
                None => {
                    let mut c = cargo(&["test"]);
                    c.args(ws).args(["--test", "wasm_goldens", "--"]);
                    c
                }
            };
            if test.is_some() {
                c.env("VELT_WASM_PREBUILT", "1");
            }
            skip_missing_tools(&mut c);
            if let Some(filter) = &selected {
                c.env("VELT_GOLDEN", filter);
            }
            c
        };
        let mut run = command();
        run.arg("--nocapture");
        let mut name = "WebAssembly goldens".to_string();
        if let Ok(shard) = std::env::var("VELT_WASM_SHARD") {
            let (i, n) = golden_archive::parse_shard(&shard)?;
            name = format!("WebAssembly goldens, shard {i}/{n}");
            let mut list = command();
            list.args(["--list", "--format", "terse"]);
            println!(
                "\x1b[36m==> the WebAssembly goldens' tests\x1b[0m\n    {}",
                show(&list)
            );
            if self.dry_run {
                run.arg(format!("<the tests of shard {i}/{n}>"));
            } else {
                let out = list
                    .current_dir(root)
                    .output()
                    .map_err(|e| format!("cannot run `{}`: {e}", show(&list)))?;
                if !out.status.success() {
                    return Err(format!(
                        "`{}` failed:\n{}",
                        show(&list),
                        String::from_utf8_lossy(&out.stderr)
                    ));
                }
                let all = golden_archive::listed_tests(&String::from_utf8_lossy(&out.stdout));
                let tests = golden_archive::shard_tests(&all, i, n);
                if tests.is_empty() {
                    return Err(format!(
                        "{name}: no tests ({} in all, fewer than {n} shards)",
                        all.len()
                    ));
                }
                run.arg("--exact").args(tests);
            }
        }
        self.step(&name, &mut run)
    }

    fn tests(
        &mut self,
        plan: &Plan,
        ws: &[String],
        half: Half,
        test_shard: Option<(usize, usize)>,
        archive: Option<&str>,
    ) -> Result<(), String> {
        let Some(filterset) = plan.filterset() else {
            return Ok(());
        };
        let needs_nextest = test_shard.is_some() || archive.is_some();
        if needs_nextest && !self.dry_run && !has_nextest() {
            return Err("VELT_TEST_SHARD and --archive need cargo-nextest".into());
        }
        // The tests that check through zig for every target run only where asked for: the
        // `c-headers` job, or a machine with `VELT_ZIG_TESTS=1`. `VELT_ZIG` alone (a job whose
        // tests build C sources) doesn't run them.
        let filterset = match crate::c_headers::zig_tests_on() {
            true => filterset,
            false => crate::c_headers::without_zig_tests(&filterset),
        };
        let filterset = half.filter(&filterset);
        let mut junit = None;
        let mut tests = if has_nextest() {
            let mut c = cargo(&["nextest", "run"]);
            c.args(test_archive::source_args(self.root, ws, half, archive));
            c.args(["--no-tests", "pass", "-E", &filterset]);
            c.args(shard::partition_args(test_shard));
            if std::env::var_os("CI").is_some() {
                let profile = junit::ci_profile(std::env::var("VELT_NEXTEST_PROFILE").ok())?;
                c.args(["--profile", profile]);
                let target = target_dir(self.root);
                if let Some(file) = write_nextest_config(self.root, &target, profile)? {
                    c.args(["--config-file", &file]);
                }
                junit = Some(target_dir(self.root).join(format!("nextest/{profile}/junit.xml")));
            }
            c
        } else {
            warn_no_nextest();
            let mut c = cargo(&["test"]);
            // Not `--doc`: the doctests are a step of their own below.
            c.args(ws).args(match half {
                Half::Both => &["--lib", "--bins", "--tests"],
                _ => half.targets(),
            });
            c.arg("--no-fail-fast");
            c.args(["--", "--skip", "golden", "--exact"]);
            c
        };
        // The WebAssembly goldens follow the golden selection (the subset runs none, and its
        // selection may be longer than Windows allows an environment variable).
        if let Some(filter) = plan.golden_env().filter(|_| !plan.os_subset) {
            tests.env("VELT_GOLDEN", filter);
        }
        tests.envs(plan.sweep_env());
        skip_missing_tools(&mut tests);
        if archive.is_some() {
            tests.env("VELT_WASM_PREBUILT", "1");
            test_archive::make_tmp_dir(&target_dir(self.root), self.dry_run)?;
        }
        if let Some(report) = &junit {
            let _ = std::fs::remove_file(report);
        }
        let name = match test_shard {
            Some((i, n)) => format!("{}, shard {i}/{n}", half.name()),
            None => half.name().to_string(),
        };
        let result = self.step(&name, &mut tests);
        if let (Err(_), Some(report)) = (&result, &junit) {
            junit::summarize_failed_tests(report);
        }
        result
    }

    fn doctests(&mut self, plan: &Plan, graph: &Graph) -> Result<(), String> {
        if !plan.rust || plan.filterset().is_none() {
            return Ok(());
        }
        let crates = doctests::crates_with_doctests(self.root, &graph.dirs);
        let selected: Vec<&String> = crates
            .iter()
            .filter(|c| plan.all_tests || plan.packages.contains(*c))
            .collect();
        if selected.is_empty() {
            return Ok(());
        }
        let mut doc = cargo(&["test", "--doc"]);
        for c in selected {
            doc.args(["-p", c]);
        }
        self.step("doctests", &mut doc)
    }

    /// The timing lint (crates/xtask/src/timing_lint.rs) on every test file and golden it
    /// covers: a few hundred files, read in well under a second.
    fn timing_lint(&mut self) -> Result<(), String> {
        let name = "timing lint";
        println!("\x1b[36m==> {name}\x1b[0m");
        let start = Instant::now();
        let files: Vec<String> = crate::changes::git(self.root, &["ls-files"])?
            .lines()
            .map(|l| l.trim().replace('\\', "/"))
            .filter(|l| crate::timing_lint::linted(l))
            .collect();
        let found = crate::timing_lint::check_files(self.root, &files);
        self.timings
            .push((name.to_string(), start.elapsed().as_secs()));
        for line in &found {
            println!("    {line}");
        }
        if !found.is_empty() {
            self.summary();
            return Err(format!("FAILED: {name} ({} unmarked waits)", found.len()));
        }
        println!("\x1b[32m    ok ({} files)\x1b[0m", files.len());
        Ok(())
    }

    /// The VS Code extension: `npm ci`, then `npm test` (tsc and its unit tests), in
    /// `editors/vscode`. Without npm the step is skipped, except in CI.
    fn vscode(&mut self) -> Result<(), String> {
        let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
        let found = Command::new(npm)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !found {
            if std::env::var_os("CI").is_some() {
                return Err("editors/vscode: npm is not installed".into());
            }
            println!("note: npm is not installed, so the VS Code extension's tests are skipped.");
            return Ok(());
        }
        // Steps run in the repository root.
        let prefix = ["--prefix", crate::plan::VSCODE];
        let mut install = Command::new(npm);
        install.args(prefix).args(["ci", "--no-audit", "--no-fund"]);
        self.step("editors/vscode: npm ci", &mut install)?;
        let mut test = Command::new(npm);
        test.args(prefix).arg("test");
        self.step("editors/vscode: npm test", &mut test)
    }

    /// `cargo fmt --check` and clippy of one of the crates outside the workspace (`dir`), which
    /// `--workspace` steps never see.
    fn own_crate_lint(&mut self, dir: &str) -> Result<(), String> {
        let manifest = own_manifest(self.root, dir);
        let name = dir.trim_end_matches('/');
        let mut fmt = cargo(&["fmt", "--check", "--manifest-path"]);
        fmt.arg(&manifest);
        self.step(&format!("cargo fmt --check ({name})"), &mut fmt)?;
        let mut clippy = cargo(&["clippy", "--manifest-path"]);
        clippy
            .arg(&manifest)
            .args(["--all-targets", "--", "-D", "warnings"]);
        self.step(&format!("clippy ({name})"), &mut clippy)
    }

    fn step(&mut self, name: &str, cmd: &mut Command) -> Result<(), String> {
        let shown = show(cmd);
        println!("\x1b[36m==> {name}\x1b[0m");
        println!("    {shown}");
        if self.dry_run {
            return Ok(());
        }
        let start = Instant::now();
        if cmd.get_current_dir().is_none() {
            cmd.current_dir(self.root);
        }
        let status = (cmd.status()).map_err(|e| format!("{name}: cannot run `{shown}`: {e}"))?;
        let secs = start.elapsed().as_secs();
        self.timings.push((name.to_string(), secs));
        if !status.success() {
            self.summary();
            return Err(format!("FAILED: {name}"));
        }
        println!("\x1b[32m    ok ({secs}s)\x1b[0m");
        Ok(())
    }

    fn summary(&self) {
        if self.timings.is_empty() {
            return;
        }
        let total: u64 = self.timings.iter().map(|(_, s)| s).sum();
        println!("\nsteps:");
        for (name, secs) in &self.timings {
            println!("  {secs:>5}s  {name}");
        }
        println!("  {total:>5}s  total");
    }
}

pub(crate) fn cargo(args: &[&str]) -> Command {
    let mut c = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.args(args);
    c
}

/// The gate runs the tests a change selects on machines without every tool: a test whose tool is
/// missing is skipped (crates/veltc/tests/missing_tool), unless the caller decides.
fn skip_missing_tools(tests: &mut Command) {
    const VAR: &str = "VELT_MISSING_TOOLS";
    if std::env::var_os(VAR).is_none() {
        tests.env(VAR, "skip");
    }
}

pub(crate) fn workspace_args() -> Vec<String> {
    vec!["--workspace".to_string()]
}

fn own_manifest(root: &Path, dir: &str) -> PathBuf {
    root.join(dir).join("Cargo.toml")
}

/// Without cargo-nextest the selection can't be applied to the tests: say so loudly, since the
/// fallback takes many times longer.
fn warn_no_nextest() {
    let bar = "!".repeat(78);
    eprintln!("\x1b[1;33m{bar}");
    eprintln!("WARNING: cargo-nextest is not installed. The test selection is IGNORED: every test");
    eprintln!("of the workspace runs, one test binary after another (over 10 minutes).");
    eprintln!("Install it once to run only the selected tests, in parallel:");
    eprintln!();
    eprintln!("    cargo install cargo-nextest --locked");
    eprintln!("{bar}\x1b[0m");
}

fn has_nextest() -> bool {
    cargo(&["nextest", "--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn target_dir(root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => root.join(dir),
        None => root.join("target"),
    }
}

/// Linux: `PATH` with the Rust toolchain's `ld.lld` in front (`<sysroot>/lib/rustlib/<host>/
/// bin/gcc-ld`, rustc's own wrapper around `rust-lld`), so the goldens link the
/// way `velt` does wherever lld is installed (`cc -fuse-ld=lld`, `velt_link`'s `fast_ld`)
/// instead of with GNU ld, which is slower (#1135). `None` elsewhere or when the toolchain has no wrapper.
fn path_with_rust_lld(root: &Path) -> Option<std::ffi::OsString> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let sysroot = Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(root)
        .output()
        .ok()?;
    let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim());
    let dir = sysroot
        .join("lib/rustlib")
        .join(host_triple().ok()?)
        .join("bin/gcc-ld");
    if !dir.join("ld.lld").is_file() {
        return None;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::iter::once(dir).chain(std::env::split_paths(&path))).ok()
}

fn host_triple() -> Result<String, String> {
    let out = Command::new("rustc")
        .arg("-vV")
        .output()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(|h| h.trim().to_string())
        .ok_or_else(|| "rustc -vV printed no host".into())
}

pub(crate) fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub(crate) fn show(cmd: &Command) -> String {
    let program = Path::new(cmd.get_program());
    let mut s = match program.file_stem() {
        Some(stem) if stem == "cargo" => "cargo".to_string(),
        _ => program.to_string_lossy().into_owned(),
    };
    for (k, v) in cmd.get_envs() {
        if let Some(v) = v {
            // A `PATH` is the caller's with a directory in front: show that one.
            let shown = match std::env::split_paths(v).next() {
                Some(first) if k == "PATH" => format!("{}:$PATH", first.display()),
                _ => v.to_string_lossy().into_owned(),
            };
            s = format!("{}={shown} {s}", k.to_string_lossy());
        }
    }
    for a in cmd.get_args() {
        let a = a.to_string_lossy();
        if a.contains([' ', '|', '&', '(']) {
            s.push_str(&format!(" '{a}'"));
        } else {
            s.push(' ');
            s.push_str(&a);
        }
    }
    s
}
