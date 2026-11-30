use std::collections::HashMap;
use std::sync::Mutex;

use super::*;
use crate::clang::object_key;

/// A memo held in memory, keeping the first value stored under a key as the build cache does.
#[derive(Default)]
struct Memo(Mutex<HashMap<Vec<u8>, Vec<u8>>>);

impl CodeCache for Memo {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn put(&self, key: &[u8], value: &[u8]) {
        let mut map = self.0.lock().unwrap();
        map.entry(key.to_vec()).or_insert_with(|| value.to_vec());
    }
}

fn zig_here() -> Result<PathBuf, String> {
    Ok(PathBuf::from("/opt/zig/zig"))
}

fn offline() -> Result<PathBuf, String> {
    Err("https://ziglang.org/download/0.17.1/zig.tar.xz: no network\nsecond line".into())
}

fn never_asked() -> Result<PathBuf, String> {
    panic!("zig was asked for")
}

fn answers(clang: &str) -> impl Fn(&Path) -> ZigAnswer + '_ {
    move |_| ZigAnswer::Answered {
        version: "0.17.1".into(),
        clang: clang.into(),
    }
}

fn not_asked(_: &Path) -> ZigAnswer {
    panic!("zig's clang was asked")
}

/// zig's clang compiles by default, keyed by zig's version and its clang's.
#[test]
fn zig_clang_is_the_default() {
    let pick = pick_with(false, Some(zig_here), &answers("clang version 22.1.8\n"));
    let Pick::Zig(zig) = pick else {
        panic!("{pick:?}")
    };
    assert_eq!(zig.zig, Path::new("/opt/zig/zig"));
    assert_eq!(zig.banner, "zig 0.17.1 clang version 22.1.8");
    assert_eq!(zig.version.as_ref().map(|v| v.major), Some(22));
    let said = zig.describe();
    assert!(said.contains("zig 0.17.1, clang 22.1.8"), "{said}");
    assert!(said.contains("$VELT_CLANG"), "{said}");
}

/// `$VELT_CLANG` is final: zig is neither had nor asked, and nothing is said.
#[test]
fn velt_clang_overrides_zig() {
    let pick = pick_with(true, Some(never_asked), &not_asked);
    assert_eq!(pick, Pick::Search { why: None });
}

/// Without a registered zig (a library user, unit tests) the search is used, saying nothing.
#[test]
fn no_registered_zig_is_the_search() {
    assert_eq!(
        pick_with(false, None, &not_asked),
        Pick::Search { why: None }
    );
}

/// A zig that can't be had (offline) or whose clang doesn't answer falls back to the search, with
/// why in one line.
#[test]
fn zig_failing_falls_back_to_the_search() {
    let Pick::Search { why: Some(why) } = pick_with(false, Some(offline), &not_asked) else {
        panic!("not a fallback")
    };
    assert!(why.contains("no network"), "{why}");
    assert!(!why.contains('\n') && !why.contains("second line"), "{why}");
    let failed = |_: &Path| ZigAnswer::Failed("`zig clang --version` took too long".into());
    let Pick::Search { why: Some(why) } = pick_with(false, Some(zig_here), &failed) else {
        panic!("not a fallback")
    };
    assert!(why.contains("took too long"), "{why}");
    let old = pick_with(false, Some(zig_here), &answers("clang version 14.0.6"));
    assert!(
        matches!(&old, Pick::Search { why: Some(w) } if w.contains("clang 14.0.6")),
        "{old:?}"
    );
}

/// An object's key names the clang: zig's and a system clang's objects are apart, and so are two
/// zig versions behind one path (a zig bump is an LLVM upgrade).
#[test]
fn the_object_key_names_the_clang() {
    let dir = std::env::temp_dir().join(format!("velt-zig-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("zig");
    std::fs::write(&file, b"zig").unwrap();
    let args = vec!["-O3".to_string(), "-c".into()];
    let zig = Clang {
        path: file.clone(),
        zig: true,
    };
    let key = |clang: &Clang, version: &str| object_key(clang, Some(version), &args, "ir");
    let now = key(&zig, "zig 0.17.1 clang version 22.1.8");
    assert_eq!(now, key(&zig, "zig 0.17.1 clang version 22.1.8"));
    assert_ne!(now, key(&zig, "zig 0.18.0 clang version 22.1.8"));
    assert_ne!(now, key(&zig, "zig 0.17.1 clang version 23.1.0"));
    let system = Clang {
        path: file,
        zig: false,
    };
    assert_ne!(now, key(&system, "zig 0.17.1 clang version 22.1.8"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What zig answers is kept as long as the file: the next build doesn't start it.
#[cfg(unix)]
#[test]
fn zig_answers_are_kept() {
    let dir = std::env::temp_dir().join(format!("velt-zig-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let zig = dir.join("zig");
    let log = dir.join("log");
    let body = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = version ]; then echo 0.17.1; exit 0; fi\n\
         if [ \"$1 $2\" = 'clang --version' ]; then echo 'clang version 22.1.8'; \
         echo 'Target: x'; exit 0; fi\nexit 1\n",
        log.display()
    );
    std::fs::write(&zig, body).unwrap();
    let mut perms = std::fs::metadata(&zig).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
    std::fs::set_permissions(&zig, perms).unwrap();
    let memo = Memo::default();
    let limit = Duration::from_secs(600);
    let starts = || std::fs::read_to_string(&log).map_or(0, |t| t.lines().count());
    for _ in 0..2 {
        match ask_zig(&zig, Some(&memo), limit) {
            ZigAnswer::Answered { version, clang } => {
                assert_eq!(
                    (version.as_str(), clang.as_str()),
                    ("0.17.1", "clang version 22.1.8")
                )
            }
            ZigAnswer::Failed(e) => panic!("{e}"),
        }
        assert_eq!(starts(), 2, "zig version, zig clang --version: once");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The pinned zig's clang is LLVM 19 or newer (#4195: else the pin moves first). Runs where
/// `$VELT_ZIG` names it.
#[test]
fn the_pinned_zig_has_llvm_19_or_newer() {
    let Some(zig) = std::env::var_os("VELT_ZIG") else {
        return;
    };
    let answer = ask_zig(Path::new(&zig), None, Duration::from_secs(600));
    let ZigAnswer::Answered { version, clang } = answer else {
        panic!("{answer:?}")
    };
    let llvm = crate::clang_probe::parse_version(&clang).unwrap();
    assert!(llvm.major >= 19, "zig {version}: {clang}");
}
