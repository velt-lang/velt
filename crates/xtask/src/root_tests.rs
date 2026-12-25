//! The workspace root `cargo xtask` runs in, and what else `main.rs` does itself.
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
        text.contains(
            "\nrobustness=full\nrobustness_files=\nfmt_corpus=\nfmt_corpus_files=\ndebug_vars=\n"
        ),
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
