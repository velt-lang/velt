//! ci.yml's `pr-site-vars` job: a change to sema's error sets compares every program of the
//! site_vars identity test (crates/veltc/tests/eager_std_identity/site_vars.rs) before merge,
//! not the queue's one in 8. pr-plan's step `site_vars` decides from the paths it lists; that
//! step's own script runs here in bash on a throwaway git history.

use std::path::Path;
use std::process::Command;

fn ci() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ci.yml"),
    )
    .unwrap()
    .replace("\r\n", "\n")
}

/// pr-plan's step `site_vars`: its paths (`SITE_VARS_PATHS`) and its script.
fn step() -> (String, String) {
    let ci = ci();
    let start = ci
        .find("      - id: site_vars\n")
        .expect("ci.yml: pr-plan's step `site_vars`");
    let lines: Vec<&str> = ci[start..].lines().skip(1).collect();
    let block = |head: &str, indent: usize| -> Vec<String> {
        let at = lines
            .iter()
            .position(|l| l.trim_end() == head)
            .unwrap_or_else(|| panic!("the step lacks `{}`", head.trim()));
        let pad = " ".repeat(indent);
        lines[at + 1..]
            .iter()
            .take_while(|l| l.starts_with(&pad))
            .map(|l| l[indent..].to_string())
            .collect()
    };
    let paths = block("          SITE_VARS_PATHS: >-", 12).join(" ");
    let script = block("        run: |", 10).join("\n");
    (paths, script)
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn the_job_compares_every_program_in_shards_and_the_ci_job_waits_for_it() {
    let ci = ci();
    assert!(ci.contains("      site_vars: ${{ steps.site_vars.outputs.run }}\n"));
    let job = ci
        .split("\n  pr-site-vars:\n")
        .nth(1)
        .expect("ci.yml: the pr-site-vars job");
    let job = &job[..job.find("\n  ci:\n").unwrap_or(job.len())];
    for want in [
        "if: needs.pr-plan.outputs.site_vars == 'true'",
        "shard: [\"1/4\", \"2/4\", \"3/4\", \"4/4\"]",
        "VELT_VIR_IDENTITY: all",
        "VELT_GOLDEN_SHARD: ${{ matrix.shard }}",
        "cargo test --workspace --test eager_std_identity --",
        "--ignored --exact site_vars::programs_with_promises_are_the_same_with_and_without_error_set_variables",
    ] {
        assert!(job.contains(want), "the pr-site-vars job lacks `{want}`");
    }
    assert!(
        ci.contains("ct-counts, pr-site-vars]") || ci.contains(", pr-site-vars,"),
        "the ci job doesn't wait for it"
    );
    assert!(
        ci.contains("\"${{ needs.pr-site-vars.result }}\""),
        "the gates' loop lacks it"
    );
    // The test the job names exists under that name.
    let test = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../veltc/tests/eager_std_identity/site_vars.rs"),
    )
    .unwrap();
    assert!(test
        .contains("fn programs_with_promises_are_the_same_with_and_without_error_set_variables()"));
}

#[test]
fn the_error_set_code_the_test_and_its_programs_start_the_job() {
    // On Windows the `bash` on PATH is WSL's launcher (System32\bash.exe), which GitHub's
    // runners have no Linux for: it fails. The ci.yml steps this runs run on Linux runners,
    // and so does this test.
    if cfg!(windows) {
        eprintln!("skipping on Windows: the ci.yml step runs on Linux");
        return;
    }
    let Some(bash) = ["bash"].into_iter().find(|b| {
        Command::new(b)
            .args(["-c", "true"])
            .output()
            .is_ok_and(|o| o.status.success())
    }) else {
        assert!(std::env::var_os("CI").is_none(), "no bash on this runner");
        eprintln!("skipping: no bash");
        return;
    };
    let (paths, script) = step();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for p in paths.split_whitespace() {
        assert!(
            root.join(p).exists(),
            "SITE_VARS_PATHS names `{p}`, which doesn't exist"
        );
    }
    let dir = std::env::temp_dir().join(format!("xtask-site-vars-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let repo = dir.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("README"), "a").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "base"]);
    let output = dir.join("github_output");
    let run_after = |file: &str| -> String {
        let p = repo.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, format!("{file}\n")).unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", file]);
        let _ = std::fs::remove_file(&output);
        let out = Command::new(bash)
            .arg("-c")
            .arg(&script)
            .current_dir(&repo)
            .env("GITHUB_OUTPUT", &output)
            .env("SITE_VARS_PATHS", &paths)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read_to_string(&output).unwrap()
    };
    for (file, want) in [
        ("crates/velt_sema/src/throws/vars.rs", "run=true\n"),
        (
            "crates/veltc/tests/eager_std_identity/site_vars.rs",
            "run=true\n",
        ),
        ("crates/veltc/tests/site_vars_identity/a.velt", "run=true\n"),
        ("crates/velt_sema/src/check/mod.rs", "run=false\n"),
        ("crates/velt_vir/src/lower/mod.rs", "run=false\n"),
        ("tests/golden/lang/fn_array_throws.velt", "run=false\n"),
        ("crates/veltc/tests/eager_std_identity.rs", "run=false\n"),
    ] {
        assert_eq!(run_after(file), want, "{file}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
