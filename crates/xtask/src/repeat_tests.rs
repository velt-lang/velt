use super::*;

fn paths(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| s.to_string()).collect()
}

fn sel(changed: &[&str], files: &[&str]) -> Selection {
    let files: Vec<String> = paths(files);
    select(
        &paths(changed),
        &BTreeSet::new(),
        |p| files.iter().any(|f| f == p),
        |dir| {
            files
                .iter()
                .filter(|f| f.rsplit_once('/').is_some_and(|(d, _)| d == dir))
                .cloned()
                .collect()
        },
    )
}

#[test]
fn changed_test_files_are_selected() {
    let files = [
        "packages/http-server/tests/h2.test.velt",
        "packages/http-server/src/h2.velt",
        "std/text/format.test.velt",
        "tests/std/fs/read.test.velt",
        "examples/apps/chat/tests/room.test.ts",
    ];
    let s = sel(&files, &files);
    assert_eq!(
        s.velt_tests.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "examples/apps/chat/tests/room.test.ts",
            "packages/http-server/tests/h2.test.velt",
            "std/text/format.test.velt",
            "tests/std/fs/read.test.velt",
        ]
    );
    assert!(s.goldens.is_empty());
    // A deleted test file has nothing to run.
    assert!(sel(&["std/text/gone.test.velt"], &[]).is_empty());
    // Library code is not a test file.
    assert!(sel(&["packages/http-server/src/h2.velt"], &files).is_empty());
}

#[test]
fn a_changed_helper_selects_the_tests_beside_it() {
    let files = [
        "tests/std/net/_server.velt",
        "tests/std/net/a.test.velt",
        "tests/std/net/b.test.velt",
        "tests/std/fs/c.test.velt",
        "packages/http-router/tests/support.velt",
        "packages/http-router/tests/x.test.velt",
    ];
    let s = sel(
        &[
            "tests/std/net/_server.velt",
            "packages/http-router/tests/support.velt",
        ],
        &files,
    );
    assert_eq!(
        s.velt_tests.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "packages/http-router/tests/x.test.velt",
            "tests/std/net/a.test.velt",
            "tests/std/net/b.test.velt",
        ]
    );
}

#[test]
fn goldens_that_run_are_selected_by_any_of_their_files() {
    let files = [
        "tests/golden/lang/a.velt",
        "tests/golden/lang/a.out",
        "tests/golden/lang/b.velt",
        "tests/golden/lang/b.out",
        "tests/golden/lang/errors/c.velt",
        "tests/golden/lang/errors/c.err",
        "tests/golden/lang/_helper.velt",
        "tests/golden/std/_dir/index.velt",
        "tests/golden/std/pkg/package.velt",
    ];
    let s = sel(
        &[
            "tests/golden/lang/a.velt",
            "tests/golden/lang/b.out",
            "tests/golden/lang/errors/c.velt",
            "tests/golden/lang/_helper.velt",
            "tests/golden/std/_dir/index.velt",
            "tests/golden/std/pkg/package.velt",
        ],
        &files,
    );
    assert_eq!(
        s.goldens.iter().map(String::as_str).collect::<Vec<_>>(),
        ["tests/golden/lang/a.velt", "tests/golden/lang/b.velt"]
    );
    assert!(s.velt_tests.is_empty());
}

#[test]
fn comment_only_changes_are_skipped() {
    let changed = paths(&["std/a.test.velt", "std/b.test.velt"]);
    let comment_only = BTreeSet::from(["std/a.test.velt".to_string()]);
    let s = select(&changed, &comment_only, |_| true, |_| vec![]);
    assert_eq!(
        s.velt_tests.into_iter().collect::<Vec<_>>(),
        ["std/b.test.velt"]
    );
}

#[test]
fn only_whole_line_comments_count_as_comments() {
    let old = "import { x } from \"y\";\n\nawait sleep(5);\n";
    let marked = "import { x } from \"y\";\n// timing: the idle timeout is the subject\n\
                  await sleep(5);\n";
    assert!(same_velt_code(old, marked));
    assert!(!same_velt_code(old, "await sleep(6);\n"));
    assert!(!same_velt_code(
        old,
        &old.replace("sleep(5);", "sleep(5); // x")
    ));
    // A golden's directives change how it runs.
    assert!(!same_velt_code(old, &format!("// check: no leaks\n{old}")));
    assert!(!same_velt_code(old, &format!("// requires: unix\n{old}")));
}

#[test]
fn the_runs_stop_at_the_time_limit() {
    let opts = Options {
        times: 3,
        jobs: 2,
        time_limit: Duration::ZERO,
        burners: 1,
        dry_run: false,
    };
    let targets = [Target {
        file: "x.test.velt".into(),
        kind: Kind::Harness {
            exe: PathBuf::from("does-not-exist"),
            dir: PathBuf::from("."),
        },
    }];
    let work = std::env::temp_dir().join(format!("xtask-repeat-{}", std::process::id()));
    assert!(run_all(Path::new("."), &targets, &work, &opts).is_empty());
}

#[test]
fn a_failed_run_names_the_file_and_the_repetition() {
    let targets = [Target {
        file: "packages/p/tests/x.test.velt".into(),
        kind: Kind::Harness {
            exe: PathBuf::from("x"),
            dir: PathBuf::from("."),
        },
    }];
    let outcome = |rep, ok| Outcome {
        file: 0,
        rep,
        ok,
        secs: 0.5,
        log: format!("FAILED test_order in run {rep}"),
    };
    let outcomes = [outcome(1, true), outcome(2, false), outcome(3, true)];
    let logs = std::env::temp_dir().join(format!("xtask-repeat-logs-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&logs);
    let opts = Options {
        times: 3,
        jobs: 2,
        time_limit: Duration::from_secs(60),
        burners: 0,
        dry_run: false,
    };
    let err = report(&targets, &outcomes, &logs, &opts, 0.0, 0.0).unwrap_err();
    assert!(
        err.contains("packages/p/tests/x.test.velt failed in repetition 2 of 3"),
        "{err}"
    );
    assert!(logs.join("packages_p_tests_x_test_velt-2.log").is_file());
    let _ = std::fs::remove_dir_all(&logs);
    assert!(report(&targets, &outcomes[..1], &logs, &opts, 0.0, 0.0).is_ok());
}

/// #4589 changed only `crates/veltc/tests/std_scheduler_carry.rs`: `repeat` said "no test file
/// changed" and the test ran once, on Linux; its merge train failed on Windows.
#[test]
fn a_changed_rust_test_file_is_repeated() {
    let carry = "crates/veltc/tests/std_scheduler_carry.rs";
    let files = [
        carry,
        "crates/veltc/tests/common/mod.rs",
        "crates/veltc/tests/golden.rs",
        "crates/veltc/src/driver.rs",
        "tests/golden/lang/a.velt",
        "tests/golden/lang/a.out",
    ];
    let s = sel(&files, &files);
    assert_eq!(s.rust_tests.iter().collect::<Vec<_>>(), [carry]);
    assert_eq!(s.files().count(), 2);
    // `--rust-only` (the pull request's Windows job) keeps only them.
    let rust = s.rust_only();
    assert_eq!(rust.files().collect::<Vec<_>>(), [carry]);
    // A deleted test file, and one whose change is only comments, have nothing to run.
    assert!(sel(&[carry], &[]).is_empty());
    let comments = select(
        &paths(&[carry]),
        &BTreeSet::from([carry.to_string()]),
        |_| true,
        |_| vec![],
    );
    assert!(comments.is_empty());
}

#[test]
fn every_run_is_told_it_runs_under_load_and_the_generator_host_gets_the_runs_limit() {
    let env = |cmd: &Command, name: &str| {
        cmd.get_envs()
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()))
    };
    // The commands `run_one` runs, for each kind of file.
    let (root, dir) = (Path::new("r"), Path::new("w/run-0-0"));
    let kinds = [
        Kind::Harness {
            exe: PathBuf::from("t"),
            dir: PathBuf::from("p"),
        },
        Kind::Golden {
            test: PathBuf::from("golden"),
        },
        Kind::Rust(repeat_rust::Built {
            exe: PathBuf::from("units_goldens"),
            dir: PathBuf::from("crates/veltc"),
        }),
    ];
    // 30 s was too little for the `units_*` tests' generator runs under load (#5176); a limit
    // the environment sets is the one the runs inherit.
    let inherited = std::env::var_os(GENERATOR_TIMEOUT).is_some();
    let limit = (!inherited).then(|| RUN_TIMEOUT_SECS.to_string());
    for kind in kinds {
        let target = Target {
            file: "crates/veltc/tests/units_goldens.rs".into(),
            kind,
        };
        let cmd = run_command(root, &target, dir);
        assert_eq!(env(&cmd, UNDER_LOAD).as_deref(), Some("1"));
        assert_eq!(env(&cmd, GENERATOR_TIMEOUT), limit);
        // No run inherits a compiler wrapper: an sccache server a run starts would keep the run's
        // temporary directory, which `run_one` deletes, and fail every later run's cargo build.
        for var in WRAPPERS {
            assert!(
                cmd.get_envs().any(|(k, v)| k == var && v.is_none()),
                "{var} is not removed from a run's environment"
            );
        }
    }
    // A limit the environment sets is not replaced.
    let mut cmd = Command::new("t");
    under_load(&mut cmd, true);
    assert_eq!(env(&cmd, GENERATOR_TIMEOUT), None);
}
