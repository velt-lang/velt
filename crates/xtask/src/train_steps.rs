//! Whether the commit pushed to `main` is a step of a merge train that is still landing
//! (`cargo xtask main-plan --trains`).
//!
//! A train's branch holds one merge per pull request, and the pull requests land on `main` one
//! after another as squash merges, so each lands with the tree of its merge on the branch. Only
//! the last one's tree is what the train's run tested. The gate after a push skips the earlier
//! ones when a newer commit is on `main`, but the plan may run in the seconds before the next one
//! lands. It then waits for it ([`next_lands`]) instead of starting the whole gate, behind which
//! the last push's run would queue.
//!
//! What can't be told (no such commit, git fails, the next one doesn't land) is no step: the gate
//! runs.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// How often [`wait_for_next`] looks at `main`, and how long it waits in between: 5 minutes in
/// all. Pull requests of a train land about a minute apart at most.
const LOOKS: u32 = 20;
const PAUSE: Duration = Duration::from_secs(15);

/// The first of `trains` (head commits of trains' passing runs) that has `commit`'s tree at a
/// step before its last.
pub fn step_of<'a>(root: &Path, commit: &str, trains: &[&'a str]) -> Option<&'a str> {
    let tree = git(root, &["rev-parse", &format!("{commit}^{{tree}}")])?;
    let landed = format!("^{commit}");
    trains.iter().copied().find(|&head| {
        // The branch may be deleted already; its commits can still be fetched.
        let here = git(root, &["cat-file", "-e", &format!("{head}^{{commit}}")]).is_some();
        if !here && git(root, &["fetch", "-q", "--no-tags", "origin", head]).is_none() {
            return false;
        }
        // The merges the train made, newest first: without the commits `main` had before it.
        let steps = ["log", "--first-parent", "--format=%T", head, &landed];
        git(root, &steps).is_some_and(|trees| trees.lines().skip(1).any(|t| t == tree))
    })
}

/// Waits until `main` on `origin` is no longer at `commit`; false when it stays there.
pub fn wait_for_next(root: &Path, commit: &str) -> bool {
    let Some(sha) = git(root, &["rev-parse", commit]) else {
        return false;
    };
    let tip = || {
        let line = git(root, &["ls-remote", "origin", "refs/heads/main"])?;
        line.split_whitespace().next().map(str::to_string)
    };
    next_lands(&sha, tip, || std::thread::sleep(PAUSE))
}

/// Looks at `main`'s `tip` up to [`LOOKS`] times, with a `pause` between two looks, until it is
/// another commit than `sha`. A look that fails (`None`) says nothing.
fn next_lands(sha: &str, mut tip: impl FnMut() -> Option<String>, mut pause: impl FnMut()) -> bool {
    (0..LOOKS).any(|look| {
        if look > 0 {
            pause();
        }
        tip().is_some_and(|tip| tip != sha)
    })
}

/// What `git <args>` prints, or `None` when it fails.
fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").current_dir(root).args(args).output();
    let out = out.ok().filter(|o| o.status.success())?;
    Some(String::from_utf8(out.stdout).ok()?.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with a train of three pull requests (`train`, merges as the train makes them)
    /// and `main`, where they land as squash merges.
    struct Repo(std::path::PathBuf);

    impl Repo {
        fn new(name: &str) -> Self {
            let dir = format!("xtask-train-steps-{}-{name}", std::process::id());
            let repo = Repo(std::env::temp_dir().join(dir));
            std::fs::create_dir_all(&repo.0).unwrap();
            repo.git(&["init", "-q", "-b", "main"]);
            repo.commit("base");
            for pr in ["a", "b", "c"] {
                repo.git(&["switch", "-q", "-c", pr, "main"]);
                repo.commit(pr);
            }
            repo.git(&["switch", "-q", "-c", "train", "main"]);
            for pr in ["a", "b", "c"] {
                repo.git(&["merge", "-q", "--no-ff", "-m", pr, pr]);
            }
            repo.git(&["switch", "-q", "main"]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
            let sign = ["-c", "commit.gpgsign=false"];
            let all: Vec<&str> = who.iter().chain(&sign).chain(args).copied().collect();
            git(&self.0, &all).unwrap_or_else(|| panic!("git {args:?}"))
        }

        fn commit(&self, file: &str) {
            std::fs::write(self.0.join(file), file).unwrap();
            self.git(&["add", file]);
            self.git(&["commit", "-q", "-m", file]);
        }

        /// Lands `pr` on `main` as a squash merge. Its message differs from the pull request's own
        /// commit: with the same one, made in the same second, both would be one commit.
        fn land(&self, pr: &str) {
            self.git(&["merge", "-q", "--squash", pr]);
            self.git(&["commit", "-q", "-m", &format!("land {pr}")]);
        }

        fn step(&self, trains: &[&str]) -> bool {
            step_of(&self.0, "HEAD", trains).is_some()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_pull_requests_before_a_trains_last_are_its_steps() {
        let repo = Repo::new("steps");
        assert!(!repo.step(&["train"]), "the commit the train starts from");
        repo.land("a");
        assert!(repo.step(&["train"]));
        assert_eq!(step_of(&repo.0, "HEAD", &["b", "train"]), Some("train"));
        repo.land("b");
        assert!(repo.step(&["train"]));
        repo.land("c");
        assert!(!repo.step(&["train"]), "nothing lands after the last");
    }

    #[test]
    fn a_commit_no_train_has_is_no_step() {
        let repo = Repo::new("others");
        // Out of order, so with a tree the train never had, though it has the pull request.
        repo.land("b");
        assert!(!repo.step(&["train"]));
        assert!(!repo.step(&[]));
        // Neither here nor to be fetched: there is no `origin`.
        assert!(!repo.step(&["0123456789012345678901234567890123456789"]));
        assert_eq!(step_of(&repo.0, "no-such-commit", &["train"]), None);
    }

    #[test]
    fn the_wait_ends_when_main_moves_and_gives_up_when_it_does_not() {
        let mut looks = 0;
        let mut pauses = 0;
        let tip = || {
            looks += 1;
            // The second look fails, as one on a bad network does.
            [Some("old"), None, Some("new")][looks - 1].map(str::to_string)
        };
        assert!(next_lands("old", tip, || pauses += 1));
        assert_eq!((looks, pauses), (3, 2));

        let mut pauses = 0;
        assert!(!next_lands("old", || Some("old".into()), || pauses += 1));
        assert_eq!(pauses, LOOKS - 1);
        assert!(!next_lands("old", || None, || ()));
        assert!(!wait_for_next(Path::new("no-such-directory"), "HEAD"));
    }
}
