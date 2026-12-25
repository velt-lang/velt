//! `.github/actions/valgrind/install.sh`, with stand-ins for `sudo`, `timeout` and `apt-get`: what
//! it asks apt for, and what it leaves for the Actions cache. Unix only, like
//! `cache_key_tests.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Logs its arguments. A download leaves one package, or fails while `fail` counts down; an
/// install fails for a package named `stale`.
const APT_GET: &str = r#"#!/bin/sh
echo "$*" >> "$T/log"
case "$*" in
*--download-only*)
  left=$(cat "$T/fail")
  if [ "$left" -gt 0 ]; then echo $((left - 1)) > "$T/fail"; exit 1; fi
  for a; do case "$a" in Dir::Cache::archives=*) echo new > "${a#*=}/valgrind_1.deb" ;; esac; done ;;
*stale*) exit 1 ;;
esac
"#;

/// A throwaway directory with the stand-ins in `bin`.
struct Runner(PathBuf);

impl Runner {
    fn new(name: &str, failing_downloads: u32) -> Runner {
        let dir =
            std::env::temp_dir().join(format!("xtask-valgrind-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("debs")).unwrap();
        let b = Runner(dir);
        b.tool("sudo", "#!/bin/sh\nexec \"$@\"\n");
        b.tool(
            "timeout",
            "#!/bin/sh\necho \"limit $3\" >> \"$T/log\"\nshift 3\nexec \"$@\"\n",
        );
        b.tool("valgrind", "#!/bin/sh\necho valgrind-3\n");
        b.tool("apt-get", APT_GET);
        std::fs::write(b.0.join("fail"), failing_downloads.to_string()).unwrap();
        std::fs::write(
            b.0.join("mirrors"),
            "http://azure.archive.ubuntu.com/ubuntu/\tpriority:1\nhttps://archive.ubuntu.com/ubuntu/\tpriority:2\n",
        )
        .unwrap();
        b
    }

    fn tool(&self, name: &str, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        let file = self.0.join("bin").join(name);
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs the script: whether it succeeded, and the log's lines.
    fn run(&self) -> (bool, Vec<String>) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = std::env::var("PATH").unwrap_or_default();
        let out = Command::new("bash")
            .arg(root.join(".github/actions/valgrind/install.sh"))
            .arg(self.0.join("debs"))
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("T", &self.0)
            .env("APT_MIRRORS", self.0.join("mirrors"))
            .output()
            .unwrap();
        let log = std::fs::read_to_string(self.0.join("log")).unwrap_or_default();
        (
            out.status.success(),
            log.lines().map(str::to_owned).collect(),
        )
    }

    fn debs(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join("debs"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn mirrors(&self) -> String {
        std::fs::read_to_string(self.0.join("mirrors")).unwrap()
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cached_packages_are_installed_without_a_download() {
    let b = Runner::new("cached", 0);
    std::fs::write(b.0.join("debs/valgrind_0.deb"), "old").unwrap();
    let (ok, log) = b.run();
    assert!(ok, "{log:?}");
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("/debs/valgrind_0.deb"), "{log:?}");
    assert_eq!(b.debs(), ["valgrind_0.deb"]);
}

#[test]
fn without_a_cache_the_packages_are_downloaded_and_kept() {
    let b = Runner::new("cold", 0);
    let (ok, log) = b.run();
    assert!(ok, "{log:?}");
    assert_eq!(log[0], "limit 120", "{log:?}");
    assert!(log[1].starts_with("update"), "{log:?}");
    assert!(
        log[2].contains("--download-only") && log[2].ends_with("valgrind libc6-dbg"),
        "{log:?}"
    );
    // The install is under no limit: a killed dpkg leaves packages half installed.
    assert!(log[3].ends_with("/valgrind_1.deb"), "{log:?}");
    assert_eq!(log.len(), 4, "{log:?}");
    assert_eq!(b.debs(), ["valgrind_1.deb"]);
    assert!(b.mirrors().contains("azure"));
}

#[test]
fn a_failed_download_is_tried_once_more_without_the_runners_mirror() {
    let b = Runner::new("retry", 1);
    let (ok, log) = b.run();
    assert!(ok, "{log:?}");
    let limits: Vec<&String> = log.iter().filter(|l| l.starts_with("limit")).collect();
    assert_eq!(limits, ["limit 120", "limit 600"]);
    assert_eq!(
        b.mirrors(),
        "https://archive.ubuntu.com/ubuntu/\tpriority:2\n"
    );
    assert_eq!(b.debs(), ["valgrind_1.deb"]);
}

#[test]
fn a_second_failed_download_fails_the_job_and_leaves_nothing_to_cache() {
    let b = Runner::new("fails", 2);
    let (ok, log) = b.run();
    assert!(!ok, "{log:?}");
    assert_eq!(
        log.iter().filter(|l| l.starts_with("limit")).count(),
        2,
        "{log:?}"
    );
    assert!(b.debs().is_empty());
}

#[test]
fn cached_packages_that_do_not_install_are_replaced() {
    let b = Runner::new("stale", 0);
    std::fs::write(b.0.join("debs/stale_0.deb"), "old").unwrap();
    let (ok, log) = b.run();
    assert!(ok, "{log:?}");
    assert_eq!(b.debs(), ["valgrind_1.deb"]);
}

#[test]
fn ci_and_nightly_install_valgrind_through_the_action() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows");
    for (file, uses) in [("ci.yml", 2), ("nightly.yml", 3)] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let direct: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("apt-get") && l.contains("valgrind"))
            .collect();
        assert!(
            direct.is_empty(),
            "{file}: use ./.github/actions/valgrind: {direct:?}"
        );
        let found = text.matches("uses: ./.github/actions/valgrind\n").count();
        assert_eq!(found, uses, "{file}");
    }
}
