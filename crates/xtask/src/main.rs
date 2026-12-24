//! `cargo xtask`: the repository's tooling.
//!
//! ```text
//! cargo xtask check                  the checks the changes since origin/main need
//! cargo xtask check --full           the whole gate (what the merge queue runs)
//! cargo xtask affected               print what `check` would run, and why
//! cargo xtask precheck               fmt, file sizes and clippy on the changed files (fast)
//! cargo xtask repeat                 run the changed test files many times at once (flakiness)
//! cargo xtask install-hooks          a pre-push hook that runs `precheck`
//! cargo xtask pr-lint                check a pull request's text and commits
//! cargo xtask gen-arch               rewrite velt/arch's instructions from velt_vir's table
//! ```
//!
//! Run `cargo xtask help` for every option.

mod c_headers;
#[cfg(all(test, unix))]
mod cache_key_tests;
mod changed_first;
mod changes;
mod check;
mod comments;
mod ct_counts;
mod doctests;
#[cfg(all(test, unix))]
mod fetch_zig_tests;
mod file_size;
mod golden_archive;
mod graph;
mod hook_tests;
mod hooks;
mod junit;
mod main_plan;
mod old_extension;
mod os;
mod os_subset;
mod package_users;
mod plan;
mod pr_lint;
mod pr_shards;
mod pr_size;
mod precheck;
mod queue_checks;
mod read_by_tests;
mod repeat;
mod repeat_rust;
#[cfg(test)]
mod requeue_tests;
mod sweep;
mod timing_lint;
mod train_steps;
#[cfg(test)]
mod units_report_tests;
#[cfg(test)]
mod yard_bisect_tests;
#[cfg(test)]
mod yard_gate_tests;
mod yardstick_gate;
#[cfg(test)]
mod yardstick_tests;
mod zig;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use check::{Options, Parts};
use graph::Graph;
use plan::Plan;

const HELP: &str = "\
cargo xtask <command> [options]

Commands:
  check       Run the quality gate: by default only the checks the changed files need
              (changed since the merge base with --base, plus uncommitted and untracked files)
  affected    Print the plan `check` would run, and why
  precheck    The fast checks most failed pull requests miss, on the changed files only:
              cargo fmt, velt fmt (std/, examples/), the file-size rule, clippy of the
              changed crates and their dependents, and the std hook table's tests
  repeat      Run each test file the changes add or edit (velt test, golden, Rust) many times at
              once, on twice as many threads as there are cores, and fail naming the file and
              the repetition that failed (crates/xtask/src/repeat.rs)
  install-hooks
              Install a git pre-push hook that runs `precheck` (shared by every worktree;
              `git push --no-verify` skips it)
  pr-lint     Check a pull request's title, description and commits for tool footers and
              trailers, session links, machine paths, review wording and the commit author
              (`cargo xtask pr-lint --help` for its options)
  main-plan   The jobs after a push to main (--event push|schedule, --tested queue|train|no,
              --base, --superseded true|false, --trains, --github;
              crates/xtask/src/main_plan.rs)
  gen-arch    Rewrite what velt_vir's instruction table generates (crates/velt_vir/src/arch):
              velt/arch's methods in std/arch/x86 and std/arch/arm and
              docs/internals/arch-c-names.md (velt_vir's tests fail while they are stale)

Options:
  --full               Check everything (the merge queue and nightly run this)
  --base <rev>         Compare with this revision (default: origin/main, else main)
  --paths <p>...       Plan for these paths instead of the git changes (with `affected`)
  --part <parts>       all (default), or a comma-separated list of: lint (fmt + clippy),
                       test (build, tests, velt fmt, smoke; as two halves: nextest, the
                       tests, and steps, the rest; nextest's halves alone: unit, integration),
                       golden (end-to-end goldens),
                       wasm (only the WebAssembly goldens, which `test` runs too; not in
                       `all`, not with `test`; VELT_WASM_SHARD=<i>/<n> runs one of n shards),
                       identity (only the VIR identity, which `golden` runs too; not with
                       `golden`; VELT_GOLDEN_SHARD=<i>/<n> runs one of n shards)
  --fast               Goldens in debug mode only, no smoke test
  --golden-modes <m>   debug or release (default: both, or debug with --fast)
  --no-smoke           Skip the smoke test (it runs only with --full, on Linux and macOS)
  --pack <file>        (--part nextest, unit or integration; golden, wasm, identity) Build what those run and pack it
                       into a file instead of running them; the path is relative to the
                       repository root
  --archive <file>     (--part nextest, unit or integration; golden, wasm, identity) Run those from a `--pack` file,
                       unpacked into a checkout at the same path, without building
                       (VELT_TEST_SHARD, VELT_GOLDEN_SHARD, VELT_WASM_SHARD=<i>/<n>: one of n shards)
  --dry-run            Print the commands without running them
  --github             (affected) Write the plan to $GITHUB_OUTPUT and $GITHUB_STEP_SUMMARY
  --times <n>          (repeat) Runs per file (default 20, or VELT_REPEAT_TIMES)
  --jobs <n>           (repeat) Runs at once (default: twice the cores, or VELT_REPEAT_JOBS)
  --time-limit <s>     (repeat) No new run after this many seconds (default 600, or
                       VELT_REPEAT_TIME_LIMIT)
  --rust-only          (repeat) Only the changed Rust test files (crates/<crate>/tests/<name>.rs)
  --force              (install-hooks) Replace a pre-push hook xtask didn't install (kept as
                       pre-push.orig)
";

#[derive(Default)]
struct Args {
    command: String,
    full: bool,
    base: Option<String>,
    paths: Option<Vec<String>>,
    part: Option<String>,
    fast: bool,
    golden_modes: Option<String>,
    no_smoke: bool,
    pack: Option<String>,
    archive: Option<String>,
    dry_run: bool,
    github: bool,
    force: bool,
    times: Option<usize>,
    jobs: Option<usize>,
    time_limit: Option<u64>,
    rust_only: bool,
}

fn parse(argv: Vec<String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut it = argv.into_iter().peekable();
    args.command = it.next().unwrap_or_else(|| "help".into());
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--full" => args.full = true,
            "--base" => args.base = Some(value("--base")?),
            "--part" => args.part = Some(value("--part")?),
            "--golden-modes" => args.golden_modes = Some(value("--golden-modes")?),
            "--fast" => args.fast = true,
            "--no-smoke" => args.no_smoke = true,
            "--pack" => args.pack = Some(value("--pack")?),
            "--archive" => args.archive = Some(value("--archive")?),
            "--dry-run" => args.dry_run = true,
            "--github" => args.github = true,
            "--force" => args.force = true,
            "--rust-only" => args.rust_only = true,
            "--times" | "--jobs" | "--time-limit" => {
                let v = value(&arg)?;
                let n: u64 = v
                    .parse()
                    .map_err(|_| format!("{arg} {v}: expected a whole number"))?;
                match arg.as_str() {
                    "--times" => args.times = Some(n as usize),
                    "--jobs" => args.jobs = Some(n as usize),
                    _ => args.time_limit = Some(n),
                }
            }
            "--paths" => {
                let mut paths = vec![];
                while let Some(p) = it.next_if(|p| !p.starts_with("--")) {
                    paths.push(p);
                }
                args.paths = Some(paths);
            }
            other => return Err(format!("unknown option `{other}` (see `cargo xtask help`)")),
        }
    }
    Ok(args)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\x1b[31m{e}\x1b[0m");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("pr-lint") => return pr_lint::main(&repo_root()?, &argv[1..]),
        Some("main-plan") => return main_plan::main(&repo_root()?, &argv[1..]),
        _ => {}
    }
    let args = parse(argv)?;
    let root = repo_root()?;
    match args.command.as_str() {
        "check" => {
            let plan = plan(&root, &args)?;
            println!("root: {}", root.display());
            print!("{}", plan.describe());
            let part = args.part.as_deref().unwrap_or("all");
            let parts = Parts::parse(part)?;
            if (args.pack.is_some() || args.archive.is_some()) && !parts.packable() {
                return Err(
                    "--pack and --archive take nextest, or golden, wasm and identity".into(),
                );
            }
            if args.pack.is_some() && args.archive.is_some() {
                return Err("--pack builds, --archive runs without building: use one".into());
            }
            let opts = Options {
                parts,
                golden_modes: args
                    .golden_modes
                    .clone()
                    .or(args.fast.then(|| "debug".to_string())),
                smoke: !args.no_smoke && !args.fast,
                pack: args.pack.clone(),
                archive: args.archive.clone(),
                dry_run: args.dry_run,
                // `--base` even with `--full` (the merge queue passes `HEAD^1`): the revision the
                // change is checked against, which std-lint's allow lists may only shrink from.
                base: args.base.clone().or_else(|| changes::default_base(&root)),
            };
            check::run(&root, &Graph::load(&root)?, &plan, &opts)?;
            println!("\x1b[32mall selected gates passed\x1b[0m");
            Ok(())
        }
        "affected" => {
            let plan = plan(&root, &args)?;
            println!("root: {}", root.display());
            print!("{}", plan.describe());
            let flake = flake_guards(&root, &args);
            print!("{}", describe_repeat(&flake));
            if args.github {
                github_outputs(&plan, &flake)?;
            }
            Ok(())
        }
        "repeat" => {
            let (mut sel, reason) = repeat_selection(&root, &args)?;
            if args.rust_only {
                sel = sel.rust_only();
            }
            println!("repeat: {reason}");
            let mut opts = repeat::Options::from_env()?;
            opts.times = args.times.unwrap_or(opts.times);
            opts.jobs = args.jobs.unwrap_or(opts.jobs);
            if let Some(secs) = args.time_limit {
                opts.time_limit = std::time::Duration::from_secs(secs);
            }
            opts.dry_run = args.dry_run;
            repeat::run(&root, &sel, &opts)
        }
        "precheck" => {
            let (paths, reason) = precheck_paths(&root, &args)?;
            let graph = Graph::load(&root)?;
            let sel = precheck::select(&graph, &paths, |p| root.join(p).exists());
            precheck::run(&root, &sel, &reason)
        }
        "gen-arch" => {
            // The table's tests compare the files with what it generates; blessed, they rewrite
            // them (crates/velt_vir/src/arch/tests.rs).
            let status = std::process::Command::new(
                std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()),
            )
            .args(["test", "-q", "-p", "velt_vir", "--lib", "arch::tests"])
            .env("VELT_BLESS", "1")
            .current_dir(&root)
            .status()
            .map_err(|e| format!("cargo: {e}"))?;
            match status.success() {
                true => Ok(()),
                false => Err("velt_vir's table tests failed".to_string()),
            }
        }
        "install-hooks" => {
            println!("{}", hooks::describe(&hooks::install(&root, args.force)?));
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("unknown command `{other}`\n\n{HELP}")),
    }
}

/// The plan for `args`, without the WebAssembly goldens when `VELT_WASM_GOLDENS=skip` (another
/// job runs them: the merge queue's shards, a pull request's `golden` job).
fn plan(root: &Path, args: &Args) -> Result<Plan, String> {
    let mut plan = changes_plan(root, args)?;
    if std::env::var("VELT_WASM_GOLDENS").as_deref() == Ok("skip") {
        plan.skip_wasm_goldens();
        plan.reasons
            .push("VELT_WASM_GOLDENS=skip: no WebAssembly goldens".into());
    }
    Ok(plan)
}

fn changes_plan(root: &Path, args: &Args) -> Result<Plan, String> {
    if args.full {
        let mut plan =
            os_subset::full_plan(root, args.base.as_deref(), &os_subset::OsScope::from_env())?;
        if std::env::var("VELT_VIR_IDENTITY").as_deref() == Ok("skip") {
            plan.vir_identity = false;
            plan.reasons
                .push("VELT_VIR_IDENTITY=skip: no VIR identity".into());
        }
        return Ok(plan);
    }
    let graph = Graph::load(root)?;
    if let Some(paths) = &args.paths {
        return Ok(Plan::for_paths(&graph, paths));
    }
    let Some(base) = args.base.clone().or_else(|| changes::default_base(root)) else {
        return Ok(Plan::unknown_changes(
            "no base revision (origin/main or main) to compare with",
        ));
    };
    match changes::changes(root, &base) {
        Ok(c) => {
            let mut plan = Plan::for_changes(&graph, &c.paths, &c.comment_only);
            os_subset::add_changed_tests(&mut plan, root, &base, &graph, &c.paths);
            Ok(plan)
        }
        Err(e) => Ok(Plan::unknown_changes(e)),
    }
}

/// The test files `repeat` runs (`--paths`, else the changes since the merge base with the
/// base revision), and where they come from.
fn repeat_selection(root: &Path, args: &Args) -> Result<(repeat::Selection, String), String> {
    let exists = |p: &str| root.join(p).is_file();
    let list_dir = |dir: &str| -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            return vec![];
        };
        entries
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| format!("{dir}/{}", e.file_name().to_string_lossy()))
            .collect()
    };
    if let Some(paths) = &args.paths {
        let sel = repeat::select(paths, &Default::default(), exists, list_dir);
        return Ok((sel, format!("{} given path(s)", paths.len())));
    }
    let base = args
        .base
        .clone()
        .or_else(|| changes::default_base(root))
        .ok_or("no base revision (origin/main or main) to compare with: pass --base or --paths")?;
    let c = changes::changes(root, &base)?;
    let skip: std::collections::BTreeSet<String> = c
        .velt_comment_only
        .union(&c.comment_only)
        .cloned()
        .collect();
    let sel = repeat::select(&c.paths, &skip, exists, list_dir);
    Ok((
        sel,
        format!("{} file(s) changed since {base}", c.paths.len()),
    ))
}

/// The changed test files a pull request repeats under load (`repeat`: every kind on Linux, the
/// Rust ones on Windows too); none with `--full` or when the changes can't be told.
fn flake_guards(root: &Path, args: &Args) -> Vec<String> {
    match repeat_selection(root, args) {
        Ok((sel, _)) if !args.full => sel.files().cloned().collect(),
        _ => vec![],
    }
}

fn describe_repeat(repeat: &[String]) -> String {
    let files = match repeat.len() {
        0 => "none (no test file changed)".to_string(),
        _ => repeat.join(", "),
    };
    format!("  repeated under load (cargo xtask repeat): {files}\n")
}

/// The files `precheck` looks at, and why: `--paths`, else the changes since the merge base
/// with the base revision, else (no base to compare with) every file in git.
fn precheck_paths(root: &Path, args: &Args) -> Result<(Vec<String>, String), String> {
    if let Some(paths) = &args.paths {
        return Ok((paths.clone(), format!("{} given path(s)", paths.len())));
    }
    let base = args.base.clone().or_else(|| changes::default_base(root));
    let why = match &base {
        Some(base) => match changes::changes(root, base) {
            Ok(c) => {
                let n = c.paths.len();
                return Ok((c.paths, format!("{n} file(s) changed since {base}")));
            }
            Err(e) => e,
        },
        None => "no base revision (origin/main or main) to compare with".into(),
    };
    let all = changes::git(root, &["ls-files"])?
        .lines()
        .map(|l| l.trim().replace('\\', "/"))
        .filter(|l| !l.is_empty())
        .collect();
    Ok((all, format!("every file ({why})")))
}

/// The `$GITHUB_OUTPUT` lines for `plan`: which parts have anything to do, the OSes the queue
/// checks (`os`), the OSes besides Linux a pull request lints on (`other_os`, the same ones: PR CI
/// otherwise runs on Linux only), and how the
/// parser's robustness test cuts the goldens in the queue, which runs `--full` and so knows no
/// changes (`robustness`, `robustness_files`: `VELT_ROBUSTNESS`, `VELT_ROBUSTNESS_FILES`; the
/// formatter's corpus: `fmt_corpus`, `fmt_corpus_files`), nor
/// whether the WebAssembly goldens run (`wasm_goldens`: `skip` when they don't; `wasm_os`: the
/// OSes that run them, [`Plan::wasm_oses`]), nor how much of
/// the VIR identity it compares (`vir_identity`, [`Plan::vir_identity_queue`]; a pull request's
/// `golden` job: `vir_identity_pr`, [`Plan::vir_identity_pr`]). The goldens and
/// the WebAssembly goldens run in shards per OS (`golden_shards`, `wasm_shards`), as do the queue's
/// tests (`queue_test_shards`, `queue_unit_apart`: [`queue_checks`]), and a pull
/// request's tests and goldens in Linux shards when it selects many (`pr_parts`, `pr_test_shards`,
/// `pr_golden_shards`, `pr_wasm_shards`, `pr_identity_shards`: [`pr_shards`]); what a push to
/// `main` runs is `cargo xtask main-plan`'s ([`main_plan`]). `c_headers` says
/// whether the `c-headers` job runs ([`Plan::c_headers`]); `zig_tests` and `zig_goldens` whether
/// the `test` and `golden` parts build C `sources` and so get the cached zig ([`zig`]).
fn github_output_text(plan: &Plan) -> String {
    let flag = |b: bool| if b { "true" } else { "false" };
    // Linux, always, stays first.
    let oses: Vec<&str> = os::QUEUE_OSES
        .iter()
        .copied()
        .filter(|name| match *name {
            "windows-latest" => plan.other_os.is_some(),
            "macos-latest" => plan.macos.is_some(),
            _ => true,
        })
        .collect();
    let oses = oses.as_slice();
    let json = |list: &[&str]| {
        let quoted: Vec<String> = list.iter().map(|os| format!("\"{os}\"")).collect();
        format!("[{}]", quoted.join(","))
    };
    let (os, other_os) = (json(oses), json(&oses[1..]));
    let golden_shards = os_subset::golden_shards_json(oses, plan.os_layers.is_none());
    let wasm_shards = os::wasm_shards_json(oses);
    let test_shards = queue_checks::github_line(oses, plan.os_layers.is_none());
    let mut text = format!(
        "full={}\nlint={}\ntest={}\ngolden={}\nos={os}\nother_os={other_os}\n\
         golden_shards={golden_shards}\nwasm_shards={wasm_shards}\n{test_shards}",
        flag(plan.full),
        "true",
        flag(plan.needs_build() || !plan.own_crates.is_empty() || plan.vscode),
        flag(plan.goldens != plan::Goldens::None),
    );
    let sweep = plan.sweep_env();
    for (output, var) in [
        ("robustness", "VELT_ROBUSTNESS"),
        ("robustness_files", "VELT_ROBUSTNESS_FILES"),
        ("fmt_corpus", "VELT_FMT_CORPUS"),
        ("fmt_corpus_files", "VELT_FMT_CORPUS_FILES"),
        ("debug_vars", "VELT_DEBUG_VARS"),
    ] {
        let value = sweep.iter().find(|(v, _)| *v == var).map_or("", |(_, x)| x);
        text.push_str(&format!("{output}={value}\n"));
    }
    text.push_str(&format!("c_headers={}\n", flag(plan.c_headers)));
    text.push_str(&format!("ct_counts={}\n", flag(plan.ct_counts)));
    text.push_str(&format!("yardstick={}\n", flag(plan.yardstick)));
    text.push_str(&format!(
        "zig_tests={}\nzig_goldens={}\n",
        flag(zig::tests(plan)),
        flag(zig::goldens(plan))
    ));
    let wasm = if plan.wasm { "" } else { "skip" };
    text.push_str(&format!("vir_identity={}\n", plan.vir_identity_queue()));
    text.push_str(&format!("vir_identity_pr={}\n", plan.vir_identity_pr()));
    text.push_str(&os_subset::github_lines(plan));
    text.push_str(&changed_first::github_line(plan));
    text.push_str(&format!("wasm_os={}\n", json(&plan.wasm_oses(oses))));
    text.push_str(&format!("wasm_goldens={wasm}\n"));
    // A pull request's tests and goldens: one job each, or shards as in the queue.
    text.push_str(&pr_shards::github_lines(plan));
    text
}

/// For CI: which parts have anything to do, and the plan as the job summary.
fn github_outputs(plan: &Plan, flake: &[String]) -> Result<(), String> {
    let append = |var: &str, text: &str| -> Result<(), String> {
        let Some(path) = std::env::var_os(var) else {
            return Ok(());
        };
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)
            .map_err(|e| format!("{var}: {e}"))?;
        f.write_all(text.as_bytes())
            .map_err(|e| format!("{var}: {e}"))
    };
    append("GITHUB_OUTPUT", &github_output_text(plan))?;
    append(
        "GITHUB_OUTPUT",
        &format!(
            "repeat={}\nrepeat_rust={}\n",
            !flake.is_empty(),
            flake.iter().any(|p| repeat_rust::is_rust_test(p)),
        ),
    )?;
    append(
        "GITHUB_STEP_SUMMARY",
        &format!("```\n{}{}```\n", plan.describe(), describe_repeat(flake)),
    )
}

/// The repository root, found at run time: the nearest ancestor of the current directory whose
/// `Cargo.toml` has a `[workspace]` table. Never the root xtask was compiled in: worktrees that
/// share one target directory share one xtask binary, which would then check another worktree.
fn repo_root() -> Result<PathBuf, String> {
    let cwd =
        std::env::current_dir().map_err(|e| format!("cannot read the current directory: {e}"))?;
    workspace_root(&cwd)
}

/// The nearest ancestor of `start` (itself included) whose `Cargo.toml` declares `[workspace]`.
fn workspace_root(start: &Path) -> Result<PathBuf, String> {
    start
        .ancestors()
        .find(|dir| {
            std::fs::read_to_string(dir.join("Cargo.toml"))
                .is_ok_and(|text| text.lines().any(|l| l.trim() == "[workspace]"))
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            format!(
                "`{}` is not inside a Cargo workspace (run `cargo xtask` from the repository)",
                start.display()
            )
        })
}

#[cfg(test)]
mod root_tests {
    use super::*;

    #[test]
    fn the_root_is_the_nearest_workspace_above_the_current_directory() {
        let base = std::env::temp_dir().join(format!("xtask-root-{}", std::process::id()));
        let member = base.join("ws").join("crates").join("a").join("src");
        std::fs::create_dir_all(&member).unwrap();
        std::fs::write(
            base.join("ws").join("Cargo.toml"),
            "[workspace]
members = [\"crates/*\"]
",
        )
        .unwrap();
        std::fs::write(
            base.join("ws").join("crates").join("a").join("Cargo.toml"),
            "[package]
name = \"a\"
",
        )
        .unwrap();
        // From a member's directory, the member's own Cargo.toml (no [workspace]) is skipped.
        assert_eq!(workspace_root(&member).unwrap(), base.join("ws"));
        assert_eq!(workspace_root(&base.join("ws")).unwrap(), base.join("ws"));
        let outside = base.join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        let err = workspace_root(&outside);
        // The temp directory itself may sit in a workspace on a developer machine; only check
        // that an answer is never inside `elsewhere`.
        assert!(err.map_or(true, |r| !r.starts_with(&outside)));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn this_process_runs_in_this_repository() {
        // `cargo test` runs xtask's tests from crates/xtask: the root is two levels up.
        let here = std::env::current_dir().unwrap();
        let root = repo_root().unwrap();
        assert!(
            here.starts_with(&root),
            "{} vs {}",
            here.display(),
            root.display()
        );
        assert!(root.join("crates").join("xtask").is_dir());
    }

    #[test]
    fn other_oses_lint_a_pull_request_only_for_os_specific_changes() {
        let everything = Plan::everything("test");
        assert!(everything.other_os.is_some());
        let text = github_output_text(&everything);
        assert!(
            text.contains("\nother_os=[\"windows-latest\",\"macos-latest\"]\n"),
            "{text}"
        );
        assert!(text.contains("\nos=[\"ubuntu-latest\",\"windows-latest\",\"macos-latest\"]\n"));
        let mut linux_only = Plan::everything("test");
        linux_only.other_os = None;
        linux_only.macos = None;
        let text = github_output_text(&linux_only);
        assert!(
            text.contains("\nother_os=[]\n") && text.contains("\nos=[\"ubuntu-latest\"]\n"),
            "{text}"
        );
        // The queue's golden shards follow the OSes.
        assert!(
            text.contains("\ngolden_shards={\"ubuntu-latest\":[\"1/"),
            "{text}"
        );
        let shards = text.lines().find(|l| l.starts_with("golden_shards="));
        assert!(shards.is_some_and(|l| !l.contains("windows")), "{text}");
    }

    #[test]
    fn windows_and_macos_are_decided_apart() {
        let line = |text: &str, name: &str| {
            let prefix = format!("{name}=");
            text.lines()
                .find_map(|l| l.strip_prefix(prefix.as_str()).map(str::to_string))
                .unwrap_or_default()
        };
        // A CI or loader change: Windows, and no macOS job of any kind.
        let mut windows = Plan::everything("test");
        windows.macos = None;
        let text = github_output_text(&windows);
        assert_eq!(line(&text, "os"), r#"["ubuntu-latest","windows-latest"]"#);
        assert_eq!(line(&text, "other_os"), r#"["windows-latest"]"#);
        for shards in ["golden_shards", "wasm_shards"] {
            let shards = line(&text, shards);
            assert!(
                shards.contains("windows") && !shards.contains("macos"),
                "{text}"
            );
        }
        // A package's file-path code: macOS, and no Windows job.
        let mut macos = Plan::everything("test");
        macos.other_os = None;
        let text = github_output_text(&macos);
        assert_eq!(line(&text, "os"), r#"["ubuntu-latest","macos-latest"]"#);
        assert_eq!(line(&text, "other_os"), r#"["macos-latest"]"#);
        for shards in ["golden_shards", "wasm_shards"] {
            let shards = line(&text, shards);
            assert!(
                shards.contains("macos") && !shards.contains("windows"),
                "{text}"
            );
        }
    }

    #[test]
    fn every_os_the_queue_checks_has_golden_shards() {
        let mut linux_only = Plan::everything("test");
        linux_only.other_os = None;
        linux_only.macos = None;
        let mut no_macos = Plan::everything("test");
        no_macos.macos = None;
        let mut no_windows = Plan::everything("test");
        no_windows.other_os = None;
        for plan in [Plan::everything("test"), linux_only, no_macos, no_windows] {
            let text = github_output_text(&plan);
            let line = |name: &str| {
                let prefix = format!("{name}=");
                text.lines()
                    .find_map(|l| l.strip_prefix(prefix.as_str()))
                    .unwrap_or_default()
                    .to_string()
            };
            let oses = line("os");
            for shards in [line("golden_shards"), line("wasm_shards")] {
                for os in os::QUEUE_OSES.iter().filter(|os| oses.contains(*os)) {
                    assert!(shards.contains(&format!("\"{os}\":[\"1/")), "{text}");
                }
            }
        }
    }

    #[test]
    fn the_queue_learns_how_to_cut_the_goldens() {
        let mut plan = Plan::everything("test");
        let text = github_output_text(&plan);
        assert!(
            text.contains("\nrobustness=\nrobustness_files=\n"),
            "{text}"
        );
        plan.sweep = sweep::Sweep::Changed(
            ["tests/golden/a/x.velt", "tests/golden/b.velt"]
                .map(String::from)
                .into(),
        );
        plan.fmt_corpus = sweep::Sweep::Changed(["std/a.velt"].map(String::from).into());
        let text = github_output_text(&plan);
        assert!(
            text.contains(
                "\nrobustness=changed\nrobustness_files=tests/golden/a/x.velt,tests/golden/b.velt\n\
                 fmt_corpus=changed\nfmt_corpus_files=std/a.velt\n"
            ),
            "{text}"
        );
        plan.sweep = sweep::Sweep::Full;
        plan.fmt_corpus = sweep::Sweep::Full;
        let text = github_output_text(&plan);
        assert!(
            text.contains("\nrobustness=full\nrobustness_files=\nfmt_corpus=\nfmt_corpus_files=\ndebug_vars=\n"),
            "{text}"
        );
    }

    #[test]
    fn ci_learns_whether_the_header_check_runs() {
        let mut plan = Plan::everything("test");
        assert!(github_output_text(&plan).contains("\nc_headers=true\n"));
        plan.c_headers = false;
        assert!(github_output_text(&plan).contains("\nc_headers=false\n"));
    }

    #[test]
    fn ci_learns_whether_the_constant_time_check_runs() {
        let mut plan = Plan::everything("test");
        assert!(github_output_text(&plan).contains("\nct_counts=true\n"));
        plan.ct_counts = false;
        assert!(github_output_text(&plan).contains("\nct_counts=false\n"));
    }

    #[test]
    fn ci_learns_whether_the_yardstick_check_runs() {
        let mut plan = Plan::everything("test");
        assert!(github_output_text(&plan).contains("\nyardstick=false\n"));
        plan.yardstick = true;
        assert!(github_output_text(&plan).contains("\nyardstick=true\n"));
    }

    #[test]
    fn ci_learns_which_parts_build_c_sources() {
        let mut plan = Plan::everything("test");
        let text = github_output_text(&plan);
        assert!(
            text.contains("\nzig_tests=true\nzig_goldens=true\n"),
            "{text}"
        );
        plan.veltc = plan::Veltc::Some(["lint".to_string()].into());
        plan.goldens = plan::Goldens::Matching(["tests/golden/std/".to_string()].into());
        let text = github_output_text(&plan);
        assert!(
            text.contains("\nzig_tests=false\nzig_goldens=false\n"),
            "{text}"
        );
        plan.veltc = plan::Veltc::Some(["packages".to_string()].into());
        let text = github_output_text(&plan);
        assert!(
            text.contains("\nzig_tests=true\nzig_goldens=false\n"),
            "{text}"
        );
    }

    #[test]
    fn the_queue_learns_whether_the_webassembly_goldens_run() {
        let mut plan = Plan::everything("test");
        let text = github_output_text(&plan);
        assert!(text.contains("\nwasm_goldens=\n"), "{text}");
        plan.wasm = false;
        let text = github_output_text(&plan);
        assert!(text.contains("\nwasm_goldens=skip\n"), "{text}");
    }

    /// A pull request's goldens: the queue's shards when every golden is selected, the one
    /// `golden` job otherwise (crates/xtask/src/pr_shards.rs).
    #[test]
    fn a_pull_request_learns_how_its_goldens_run() {
        let mut plan = Plan::everything("test");
        let text = github_output_text(&plan);
        assert!(text.contains("\npr_parts=[\"lint\",\"steps\"]\n"), "{text}");
        assert!(text.contains("\npr_golden_shards=[\"1/"), "{text}");
        plan.goldens = plan::Goldens::None;
        let text = github_output_text(&plan);
        assert!(
            text.contains("\npr_parts=[\"lint\",\"steps\",\"golden\"]\n"),
            "{text}"
        );
        assert!(text.contains("\npr_golden_shards=[]\n"), "{text}");
    }
}
