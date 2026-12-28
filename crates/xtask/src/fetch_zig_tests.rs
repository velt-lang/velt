//! scripts/fetch-zig.sh against a `curl` that serves files from a directory: which hosts it asks,
//! and that only the archive with the pinned SHA-256 is unpacked.

use std::path::{Path, PathBuf};
use std::process::Command;

const OFFICIAL: &str = "https://ziglang.org/";

/// `curl` for the script: logs its arguments, fails like a transfer that is too slow (28) for a
/// URL containing a word of `$SLOW` when a speed limit is given, serves another archive for one
/// containing a word of `$WRONG`, and the pinned one otherwise.
const CURL: &str = r#"#!/usr/bin/env bash
echo "$*" >> "$FAKE/log"
limited= out= url=
while [ $# -gt 0 ]; do
    case "$1" in
        --speed-limit) limited=1; shift ;;
        -o) out=$2; shift ;;
        https://*) url=$1 ;;
    esac
    shift
done
for word in $SLOW; do
    case "$url" in *"$word"*) [ -z "$limited" ] || exit 28 ;; esac
done
for word in $WRONG; do
    case "$url" in *"$word"*) cp "$FAKE/wrong.tar.xz" "$out"; exit 0 ;; esac
done
cp "$FAKE/right.tar.xz" "$out"
"#;

/// A copy of the script beside a pin of its own, removed on drop.
struct Fake(PathBuf);

impl Fake {
    fn new(name: &str) -> Fake {
        let dir = std::env::temp_dir().join(format!("fetch-zig-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let fake = Fake(dir);
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fetch-zig.sh");
        fake.write(
            "scripts/fetch-zig.sh",
            &std::fs::read_to_string(script).unwrap(),
        );
        fake.write("bin/curl", CURL);
        let sha = fake.archive("right");
        fake.archive("wrong");
        let top = top();
        let host = top
            .strip_prefix("zig-")
            .unwrap()
            .strip_suffix("-9.9.9")
            .unwrap();
        fake.write(
            "packages/vpm/src/toolchain/zig.velt",
            &format!("export const ZIG_VERSION: string = \"9.9.9\";\n  [\"{host}\", \"{sha}\"],\n"),
        );
        fake.bash("chmod +x bin/curl");
        fake
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.0.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn bash(&self, line: &str) -> String {
        let out = Command::new("bash")
            .args(["-c", line])
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(out.status.success(), "{line}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// `<name>.tar.xz`, whose `zig` holds `name`, and its SHA-256.
    fn archive(&self, name: &str) -> String {
        let top = top();
        self.write(&format!("{name}/{top}/zig"), name);
        let sum = self.bash(&format!(
            "tar -cJf {name}.tar.xz -C {name} {top}
             if command -v sha256sum >/dev/null; then sha256sum {name}.tar.xz
             else shasum -a 256 {name}.tar.xz; fi"
        ));
        sum.split(' ').next().unwrap().to_string()
    }

    /// Runs the script: the `zig` it fetched, if it succeeded, and the URLs it asked for.
    fn fetch(&self, slow: &str, wrong: &str) -> (Option<String>, Vec<String>) {
        let path = std::env::var("PATH").unwrap_or_default();
        let out = Command::new("bash")
            .args(["scripts/fetch-zig.sh", "home"])
            .current_dir(&self.0)
            .env("PATH", format!("{}:{path}", self.0.join("bin").display()))
            .env("FAKE", &self.0)
            .env("SLOW", slow)
            .env("WRONG", wrong)
            .output()
            .unwrap();
        let log = std::fs::read_to_string(self.0.join("log")).unwrap_or_default();
        let urls = log
            .lines()
            .map(|l| l.rsplit(' ').next().unwrap().to_string())
            .collect();
        let zig = String::from_utf8(out.stdout).unwrap();
        let zig = out
            .status
            .success()
            .then(|| std::fs::read_to_string(self.0.join(zig.trim())).unwrap());
        (zig, urls)
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn top() -> String {
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    format!("zig-{}-{os}-9.9.9", std::env::consts::ARCH)
}

#[test]
fn ziglang_org_comes_first() {
    let (zig, urls) = Fake::new("first").fetch("", "");
    assert_eq!(zig.as_deref(), Some("right"));
    let url = format!("{OFFICIAL}download/9.9.9/{}.tar.xz", top());
    assert_eq!(urls, [url]);
}

#[test]
fn a_mirror_serves_what_ziglang_org_serves_too_slowly() {
    let (zig, urls) = Fake::new("slow").fetch("ziglang.org", "");
    assert_eq!(zig.as_deref(), Some("right"));
    assert_eq!(urls.len(), 2, "{urls:?}");
    assert!(!urls[1].starts_with(OFFICIAL), "{urls:?}");
}

#[test]
fn an_archive_with_another_checksum_is_not_unpacked() {
    let (zig, urls) = Fake::new("wrong").fetch("ziglang.org", "hexops");
    assert_eq!(zig.as_deref(), Some("right"));
    assert_eq!(urls.len(), 3, "{urls:?}");

    let fake = Fake::new("all-wrong");
    let (zig, _) = fake.fetch("", "https://");
    assert_eq!(zig, None);
    let left = fake.bash("find home -type f");
    assert_eq!(left, "", "the script left something behind");
}

#[test]
fn a_connection_slow_to_every_host_still_gets_it() {
    let (zig, urls) = Fake::new("all-slow").fetch("https://", "");
    assert_eq!(zig.as_deref(), Some("right"));
    assert!(urls.len() > 3, "{urls:?}");
    assert!(urls.last().unwrap().starts_with(OFFICIAL), "{urls:?}");
}

/// On Windows the machine's own processor picks zig, as Windows keeps it in the registry: Git Bash is an
/// x86_64 program on an arm64 machine too, and so is what its `uname -m` says (#7396).
#[test]
fn an_arm64_windows_gets_its_own_zig_from_an_x86_64_shell() {
    let fake = Fake::new("windows");
    fake.write(
        "bin/uname",
        "#!/usr/bin/env bash\n[ \"$1\" = -m ] && echo x86_64 || echo MINGW64_NT-10.0-26200\n",
    );
    fake.write(
        "bin/reg",
        "#!/usr/bin/env bash\n[ -n \"$MACHINE\" ] || exit 1\n\
         printf '    PROCESSOR_ARCHITECTURE    REG_SZ    %s\\r\\n' \"$MACHINE\"\n",
    );
    fake.bash("chmod +x bin/uname bin/reg");
    let picks = |machine: &str| {
        // Nothing is pinned for Windows here, so the script says for which host it looked.
        let line = format!(
            "PATH=\"$PWD/bin:$PATH\" MACHINE={machine} bash scripts/fetch-zig.sh home 2>&1 || true"
        );
        let said = fake.bash(&line);
        let host = said.split("no zig pinned for ").nth(1);
        host.and_then(|h| h.split(' ').next())
            .unwrap_or(&said)
            .to_string()
    };
    assert_eq!(picks("ARM64"), "aarch64-windows");
    assert_eq!(picks("AMD64"), "x86_64-windows");
    // A registry that can't be read: as `uname` says.
    assert_eq!(picks(""), "x86_64-windows");
}
