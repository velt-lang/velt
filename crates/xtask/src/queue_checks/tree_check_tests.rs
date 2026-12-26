//! scripts/tree-check.sh in repositories of its own: `main`, pull requests from it, and a train
//! that merges them. The script runs on Linux in CI, and wherever trains are built.

use std::path::{Path, PathBuf};
use std::process::Command;

const CODEC: &str = "crates/a/src/codec.rs";
const OK: &str = "file sizes and FORMAT numbers of the merged tree: ok\n";

/// A codec of format `n`; `rest` is far enough from the number to merge without a conflict.
fn codec(n: u32, rest: &str) -> String {
    format!("/// Doc.\npub(crate) const FORMAT: u32 = {n};\n\n\n\n\n// {rest}\n")
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Repo(PathBuf);

impl Repo {
    /// `main` with the rule's file and a codec of format 1.
    fn new(name: &str) -> Self {
        let dir = format!("xtask-tree-check-{}-{name}", std::process::id());
        let repo = Repo(std::env::temp_dir().join(dir));
        std::fs::create_dir_all(&repo.0).unwrap();
        repo.git(&["init", "-q", "-b", "main"]);
        let rule = "crates/xtask/src/file_size.rs";
        repo.write(rule, &std::fs::read_to_string(root().join(rule)).unwrap());
        repo.commit(CODEC, &codec(1, "rest"));
        repo
    }

    fn git(&self, args: &[&str]) {
        self.git_at("", args);
    }

    /// `git` with the committer's date `date` ("" for now).
    fn git_at(&self, date: &str, args: &[&str]) {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
        let sign = ["-c", "commit.gpgsign=false"];
        let mut git = Command::new("git");
        let git = git.current_dir(&self.0).args(who).args(sign).args(args);
        if !date.is_empty() {
            git.env("GIT_COMMITTER_DATE", date);
        }
        assert!(git.status().unwrap().success(), "git {args:?}");
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn commit(&self, file: &str, text: &str) {
        self.write(file, text);
        self.git(&["add", "."]);
        self.git(&["commit", "-q", "-m", file]);
    }

    /// A pull request from `main`, with a file of its own and `format` if it raises that.
    fn pull(&self, name: &str, format: Option<u32>) {
        self.git(&["switch", "-q", "-c", name, "main"]);
        self.commit(&format!("crates/a/src/{name}.rs"), "//\n");
        if let Some(n) = format {
            self.commit(CODEC, &codec(n, "rest"));
        }
    }

    fn train(&self, pulls: &[&str]) {
        self.git(&["switch", "-q", "-C", "train", "main"]);
        for pull in pulls {
            let subject = format!("train: {pull}");
            self.git(&["merge", "-q", "--no-ff", "-m", &subject, pull]);
        }
    }

    /// Whether the script passes, and what it prints.
    fn check(&self, args: &[&str]) -> (bool, String) {
        let mut script = Command::new("bash");
        script.arg(root().join("scripts/tree-check.sh")).args(args);
        script.current_dir(&self.0).env_remove("GITHUB_ACTIONS");
        let out = script.output().unwrap();
        assert!(out.stderr.is_empty(), "{out:?}");
        (out.status.success(), String::from_utf8(out.stdout).unwrap())
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn passes() -> (bool, String) {
    (true, OK.to_string())
}

#[test]
fn two_pull_requests_that_raise_a_format_to_the_same_number_are_told() {
    let repo = Repo::new("format");
    repo.pull("a", Some(2));
    repo.pull("b", None);
    repo.pull("c", Some(2));
    repo.train(&["a", "b"]);
    assert_eq!(repo.check(&["main"]), passes());
    repo.train(&["a", "b", "c"]);
    let told = format!(
        "{CODEC}: \"train: c\" raises FORMAT to 2, which it was already: raise it once more\n"
    );
    assert_eq!(repo.check(&["main"]), (false, told));
    // Settled on the train itself.
    repo.commit(CODEC, &codec(3, "rest"));
    assert_eq!(repo.check(&["main"]), passes());
}

#[test]
fn a_change_of_the_codecs_file_that_raises_nothing_is_fine() {
    let repo = Repo::new("no-raise");
    repo.pull("a", None);
    repo.commit(CODEC, &codec(1, "other"));
    repo.train(&["a"]);
    assert_eq!(repo.check(&["main"]), passes());
}

#[test]
fn a_pull_request_on_top_of_another_shares_its_format() {
    let repo = Repo::new("on-top");
    repo.pull("a", Some(2));
    repo.git(&["switch", "-q", "-c", "b"]);
    repo.commit("crates/a/src/b.rs", "//\n");
    repo.train(&["a", "b"]);
    assert_eq!(repo.check(&["main"]), passes());
}

/// The pull request on top was brought up to date with `main`, so that it and the train have two
/// merge bases: `main` and the other pull request's head. `git merge-base` names the newer one.
#[test]
fn a_pull_request_on_top_of_another_that_merged_main_shares_its_format() {
    let repo = Repo::new("two-bases");
    repo.pull("a", Some(2));
    repo.git(&["switch", "-q", "main"]);
    repo.write("crates/a/src/moved.rs", "//\n");
    repo.git(&["add", "."]);
    repo.git_at("2099-01-01T00:00:00Z", &["commit", "-q", "-m", "moved"]);
    repo.git(&["switch", "-q", "-c", "b", "a"]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "main", "main"]);
    repo.commit("crates/a/src/b.rs", "//\n");
    repo.train(&["a", "b"]);
    assert_eq!(repo.check(&["main"]), passes());
    // What it raises itself is told.
    repo.git(&["switch", "-q", "-c", "c", "a"]);
    repo.commit(CODEC, &codec(3, "rest"));
    repo.git(&["switch", "-q", "b"]);
    repo.commit(CODEC, &codec(3, "rest"));
    repo.train(&["a", "c", "b"]);
    let told = format!(
        "{CODEC}: \"train: b\" raises FORMAT to 3, which it was already: raise it once more\n"
    );
    assert_eq!(repo.check(&["main"]), (false, told));
}

#[test]
fn a_format_main_has_raised_since_the_pull_request_began_is_told() {
    let repo = Repo::new("main-moved");
    repo.pull("a", Some(2));
    repo.git(&["switch", "-q", "main"]);
    repo.commit(CODEC, &codec(2, "rest"));
    repo.train(&["a"]);
    assert!(!repo.check(&["main"]).0);
}

/// The merged tree has the slack and names what is over the limit; a pull request's own files
/// have none.
#[test]
fn a_merged_tree_has_a_slack_that_a_pull_request_does_not() {
    let repo = Repo::new("size");
    let lines = |n: usize| "x\n".repeat(n - 1) + "last, without a newline";
    repo.git(&["tag", "start"]);
    repo.commit("crates/a/src/long.rs", &lines(800));
    repo.commit("crates/a/src/x/tests/long.rs", &lines(1000));
    repo.commit("crates/a/README.md", &lines(2000));
    assert_eq!(repo.check(&["main"]), passes());
    let changed = "file sizes of the changed files: ok\n";
    assert_eq!(repo.check(&["--changed", "start"]), (true, changed.into()));

    repo.commit("crates/a/src/long.rs", &lines(850));
    let note =
        "note: crates/a/src/long.rs: 850 lines, over 800: the next change of it has to split it\n";
    assert_eq!(repo.check(&["main"]), (true, format!("{note}{OK}")));
    let told = "crates/a/src/long.rs: 850 lines (limit 800) — split it by concern\n";
    assert_eq!(repo.check(&["--changed", "start"]), (false, told.into()));
    // Not this pull request's.
    repo.commit("crates/a/src/other.rs", "//\n");
    assert_eq!(repo.check(&["--changed", "HEAD^1"]), (true, changed.into()));

    repo.commit("crates/a/src/long.rs", &lines(851));
    repo.commit("crates/a/src/x/tests/long.rs", &lines(1051));
    // The last file the script reads.
    repo.commit("crates/z/src/lib.rs", &lines(851));
    let told = "crates/a/src/long.rs: 851 lines (limit 800) — split it by concern\n\
                crates/a/src/x/tests/long.rs: 1051 lines (limit 1000) — split it by concern\n\
                crates/z/src/lib.rs: 851 lines (limit 800) — split it by concern\n";
    assert_eq!(repo.check(&["main"]), (false, told.into()));
}

/// Nothing to compare with, or no limits to read, is a failure.
#[test]
fn what_it_cannot_check_fails() {
    let repo = Repo::new("closed");
    assert!(!repo.check(&["no-such-commit"]).0);
    assert!(!repo.check(&["--changed", "no-such-commit"]).0);
    repo.commit("crates/xtask/src/file_size.rs", "//\n");
    assert!(!repo.check(&["main"]).0);
}

#[test]
fn a_run_and_a_train_check_the_tree_first() {
    let read = |path: &str| std::fs::read_to_string(root().join(path)).unwrap();
    let ci = read(".github/workflows/ci.yml");
    // Before the plan: its outputs start the jobs that run on `always()`.
    for (job, call) in [
        (
            "queue-plan",
            "bash scripts/tree-check.sh \"$(git merge-base",
        ),
        ("pr-plan", "bash scripts/tree-check.sh --changed HEAD^1"),
    ] {
        let plan = ci.split(&format!("\n  {job}:\n")).nth(1).unwrap();
        let before = plan.split("- id: plan\n").next().unwrap();
        assert!(before.contains(call), "{job}");
    }
    let train = read(".claude/scripts/train.sh");
    let (before, _) = train.split_once("\ngit push ").unwrap();
    assert!(before.contains("scripts/tree-check.sh"));
}
