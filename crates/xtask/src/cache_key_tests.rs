//! `.github/actions/setup/rust-cache-key.sh`: the edits that change the dependencies' compiled
//! output move the key, and the others (a release's version bump, comments, the workspace's own
//! crates) keep it. Unix only: on Windows `bash` may be WSL's, which can't run in a Windows
//! directory; the script itself has nothing specific to an OS.

use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = r#"[workspace]
members = ["crates/*"]

[workspace.package]
version = "0.2.2"

[workspace.dependencies]
a = { path = "crates/a" }

[profile.dev]
opt-level = 1
"#;

const CRATE: &str = r#"[package]
name = "a"
version.workspace = true

[dependencies]
serde = { version = "1", features = ["derive"] }

[target.'cfg(unix)'.dependencies]
libc = "0.2"
"#;

const LOCK: &str = r#"version = 4

[[package]]
name = "a"
version = "0.2.2"

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;

/// A throwaway checkout with a workspace of one crate.
struct Repo(PathBuf);

impl Repo {
    fn new() -> Repo {
        // Tests run in parallel in one process and can read the same time: only the counter tells
        // their directories apart.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "xtask-cache-key-{}-{nanos}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let repo = Repo(dir);
        let ok = Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo.0)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git init");
        repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.90.0\"\n");
        repo.write("Cargo.toml", ROOT);
        repo.write("crates/a/Cargo.toml", CRATE);
        repo.write("Cargo.lock", LOCK);
        repo
    }

    /// Writes `path` and adds it to the index (the script lists the manifests with `git ls-files`).
    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        let ok = Command::new("git")
            .args(["add", path])
            .current_dir(&self.0)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git add {path}");
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.0.join(path)).unwrap();
        assert!(text.contains(from), "{path} has no {from:?}");
        self.write(path, &text.replacen(from, to, 1));
    }

    fn git(&self, args: &[&str]) {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&self.0)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn key(&self) -> String {
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.github/actions/setup/rust-cache-key.sh");
        let out = Command::new("bash")
            .arg(script)
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let key = String::from_utf8(out.stdout).unwrap().trim().to_string();
        assert!(key.starts_with("gate-"), "{key}");
        key
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Applies `change` to a fresh checkout and says whether the key moved.
fn moves(change: impl Fn(&Repo)) -> bool {
    let repo = Repo::new();
    let before = repo.key();
    change(&repo);
    before != repo.key()
}

#[test]
fn a_release_comments_and_own_crates_keep_the_key() {
    // A release bumps the workspace version and the workspace's own entries in Cargo.lock.
    assert!(!moves(|r| {
        r.edit("Cargo.toml", "version = \"0.2.2\"", "version = \"0.3.0\"");
        r.edit("Cargo.lock", "version = \"0.2.2\"", "version = \"0.3.0\"");
    }));
    assert!(!moves(|r| r.edit(
        "Cargo.toml",
        "opt-level = 1\n",
        "# Fast enough.\nopt-level = 1  \n\n"
    )));
    // One of the workspace's own crates as a new dependency, and a new member.
    assert!(!moves(|r| {
        r.edit(
            "crates/a/Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\nb = { path = \"../b\" }\n",
        );
        r.write(
            "crates/b/Cargo.toml",
            "[package]\nname = \"b\"\nversion.workspace = true\n",
        );
    }));
    // A manifest outside the workspace.
    assert!(!moves(
        |r| r.write("bench/x/Cargo.toml", "[dependencies]\ntokio = \"1\"\n")
    ));
}

#[test]
fn what_the_dependencies_are_built_with_moves_the_key() {
    assert!(moves(|r| r.edit(
        "Cargo.toml",
        "opt-level = 1",
        "opt-level = 2"
    )));
    assert!(moves(|r| r.edit(
        "Cargo.toml",
        "[profile.dev]",
        "[profile.release]\nlto = \"thin\"\n\n[profile.dev]"
    )));
    assert!(moves(|r| r.edit(
        "crates/a/Cargo.toml",
        "[\"derive\"]",
        "[]"
    )));
    assert!(moves(|r| r.edit(
        "crates/a/Cargo.toml",
        "libc = \"0.2\"",
        "libc = \"0.3\""
    )));
    assert!(moves(|r| r.edit(
        "crates/a/Cargo.toml",
        "version.workspace = true\n",
        "version.workspace = true\n\n[features]\nfast = [\"serde/std\"]\n"
    )));
    assert!(moves(|r| r.write(
        ".cargo/config.toml",
        "[build]\nrustflags = [\"-C\", \"target-cpu=native\"]\n"
    )));
    assert!(moves(|r| r.edit("Cargo.lock", "1.0.0", "1.0.1")));
    assert!(moves(|r| r.edit("rust-toolchain.toml", "1.90.0", "1.91.0")));
}

/// A change that moves the key gets main's, to start from its entry; one that keeps it gets none.
#[test]
fn a_moved_key_falls_back_to_mains() {
    let main = Repo::new();
    let change = Repo::new();
    // `git ls-files crates/*/Cargo.toml` takes a crate's inner manifests too.
    for repo in [&main, &change] {
        repo.write("crates/a/tests/inner/Cargo.toml", CRATE);
    }
    main.git(&["checkout", "-q", "-b", "main"]);
    main.git(&["commit", "-q", "-m", "main"]);
    change.git(&["remote", "add", "origin", main.0.to_str().unwrap()]);
    let older = || {
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.github/actions/setup/rust-cache-older-key.sh");
        let out = Command::new("bash")
            .arg(script)
            .arg(change.key())
            .current_dir(&change.0)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    assert_eq!(older(), "");
    change.edit("Cargo.lock", "1.0.0", "1.0.1");
    assert_ne!(change.key(), main.key());
    assert_eq!(older(), main.key());
    // The setup action restores that entry and leaves saving to main's own key.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let setup = std::fs::read_to_string(root.join(".github/actions/setup/action.yml")).unwrap();
    let restore = setup
        .split("if: steps.older-rust-cache-key.outputs.key != ''")
        .nth(1)
        .and_then(|rest| rest.split("\n    - ").next())
        .expect("action.yml: the step that restores main's entry");
    for want in [
        "shared-key: ${{ steps.older-rust-cache-key.outputs.key }}",
        "save-if: \"false\"",
    ] {
        assert!(restore.contains(want), "action.yml: `{want}`");
    }
}

/// Cargo takes the linker into every crate's fingerprint: a job that sets one of its own after the
/// dependency cache is restored compiles every dependency again (the Windows test build did until
/// 2026-12-24). So the setup action sets it for all of them, and both keys name it.
#[test]
fn every_windows_job_links_with_the_linker_the_dependency_cache_was_made_with() {
    let github = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github");
    let setup = std::fs::read_to_string(github.join("actions/setup/action.yml")).unwrap();
    let set = "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=rust-lld";
    let (before, after) = setup.split_once(set).expect("setup sets the linker");
    assert!(!before.contains("Swatinem/rust-cache@"));
    let keys: Vec<&str> = after
        .lines()
        .filter(|l| l.contains("shared-key:"))
        .collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    for key in keys {
        assert!(
            key.ends_with("${{ steps.cargo-linker.outputs.suffix }}"),
            "{key}"
        );
    }
    for entry in std::fs::read_dir(github.join("workflows")).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("_MSVC_LINKER"), "{}", path.display());
    }
}

/// Every run whose jobs pack what clang compiled (clang-objects.sh) must have noted before what
/// it restored, or it packs nothing and `main`'s entry goes stale: trains, which are dispatched
/// runs, packed nothing until 2026-12-23. Those runs write nothing to sccache's store, where only
/// their own branch could read it, and neither do pull requests.
#[test]
fn a_queue_entry_and_a_train_note_clangs_objects_and_leave_sccaches_alone() {
    let read = |p: &str| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::fs::read_to_string(root.join(p)).unwrap()
    };
    let setup = read(".github/actions/setup/action.yml");
    let both = "(github.event_name == 'merge_group' || github.event_name == 'workflow_dispatch')";
    let note = setup
        .split("- name: note clang's objects")
        .nth(1)
        .and_then(|s| s.split("clang-objects.sh\" list").next())
        .expect("setup's step that notes the objects");
    assert!(note.contains(both), "{note}");
    let goldens = read(".github/workflows/queue-goldens.yml");
    let pack = goldens.split("clang-objects.sh pack").next().unwrap();
    assert!(pack[pack.len() - 400..].contains(both));
    assert!(setup.contains(
        "merge_group | workflow_dispatch | pull_request) echo \"SCCACHE_GHA_RW_MODE=READ_ONLY\" ;;"
    ));
}

/// `clang-objects.sh trim`: the objects compiled last stay, up to the limit, and nothing else in
/// the cache is touched. The script needs GNU's `stat` and `xargs`, and runs on Linux only.
#[cfg(target_os = "linux")]
#[test]
fn trimming_clangs_objects_deletes_the_oldest() {
    let dir = std::env::temp_dir().join(format!("xtask-clang-trim-{}", std::process::id()));
    let llvm = dir.join("target/velt-build-cache/v1/llvm");
    let write = |path: &str, age: u64| {
        let path = llvm.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(400_000).unwrap();
        let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        file.set_modified(when).unwrap();
        path
    };
    // Named so that the order of the names is not the order of the times.
    let object = |first: &str, age| write(&format!("large/{first}/{}", first.repeat(31)), age);
    let oldest = object("bb", 4000);
    let old = object("dd", 3000);
    let newer = object("aa", 2000);
    let newest = object("cc", 1000);
    let pack = write("packs/0", 9000);
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/actions/setup/clang-objects.sh");
    let trim = |limit: &str| {
        let out = std::process::Command::new("bash")
            .arg(&script)
            .args(["trim", limit])
            .current_dir(&dir)
            .env("RUNNER_TEMP", &dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(trim("2"), "0 objects deleted, 4 kept\n");
    assert_eq!(trim("1"), "2 objects deleted, 2 kept\n");
    let left = [&oldest, &old, &newer, &newest, &pack].map(|p| p.exists());
    assert_eq!(left, [false, false, true, true, true]);
    assert_eq!(trim("0"), "2 objects deleted, 0 kept\n");
    assert_eq!(trim("1"), "0 objects deleted, 0 kept\n");
    std::fs::remove_dir_all(&dir).unwrap();
}
