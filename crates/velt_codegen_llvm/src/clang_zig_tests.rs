#[cfg(unix)]
use std::collections::HashMap;
#[cfg(unix)]
use std::sync::Mutex;

use super::*;
use crate::clang::object_key;

/// A memo held in memory, keeping the first value stored under a key as the build cache does
/// (for the tests of zig scripts, which run on Unix).
#[cfg(unix)]
#[derive(Default)]
struct Memo(Mutex<HashMap<Vec<u8>, Vec<u8>>>);

#[cfg(unix)]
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

const PIN: Option<&str> = Some("22.1.8");

fn none_pinned(_: &str) -> Option<PinnedClang> {
    None
}

/// A system clang of the version asked for.
fn pinned_here(pin: &str) -> Option<PinnedClang> {
    let banner = format!("clang version {pin}");
    Some(PinnedClang {
        path: PathBuf::from("/usr/lib/llvm-22/bin/clang"),
        version: crate::clang_probe::parse_version(&banner),
        banner,
    })
}

/// A system clang of exactly the pinned version compiles: zig is neither had nor asked.
#[test]
fn a_system_clang_of_the_pinned_version_is_used() {
    let pick = pick_with(
        false,
        Some(never_asked),
        false,
        PIN,
        &pinned_here,
        &not_asked,
    );
    let Pick::Pinned(found) = pick else {
        panic!("{pick:?}")
    };
    assert_eq!(found.path, Path::new("/usr/lib/llvm-22/bin/clang"));
    let said = found.describe();
    assert!(
        said.contains("clang 22.1.8") && said.contains("pinned LLVM"),
        "{said}"
    );
    // None of that version: zig's clang.
    let pick = pick_with(
        false,
        Some(zig_here),
        false,
        PIN,
        &none_pinned,
        &answers("clang version 22.1.8"),
    );
    assert!(matches!(pick, Pick::Zig(_)), "{pick:?}");
}

/// Only LLVM's clang of exactly that version counts.
#[test]
fn the_pinned_version_is_matched_exactly() {
    let is = |banner: &str| {
        crate::clang_probe::parse_version(banner).is_some_and(|v| v.is_release("22.1.8"))
    };
    assert!(is(
        "clang version 22.1.8 (https://github.com/llvm/llvm-project 3b5b5c1e)"
    ));
    assert!(is(
        "Ubuntu clang version 22.1.8 (++20260115083010+3b5b5c1ec4a3-1~exp1~20260115083126.10)"
    ));
    assert!(is("Homebrew clang version 22.1.8"));
    assert!(!is("clang version 22.1.7"));
    assert!(!is("clang version 22.1.80"));
    assert!(!is("clang version 23.1.8"));
    assert!(!is("clang version 22.1.8git"));
    assert!(!is("Apple clang version 22.1.8 (clang-2200.0.1.1)"));
}

/// The search's candidates are asked in order, each file once; the first of the version that
/// compiles here is the one.
#[cfg(unix)]
#[test]
fn the_first_clang_of_the_version_that_compiles_is_found() {
    use crate::clang_search::of_version;
    let dir = std::env::temp_dir().join(format!("velt-pinned-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let names = [
        "clang",
        "clang-old",
        "clang-apple",
        "clang-broken",
        "clang-22",
        "clang-22b",
    ];
    for n in names {
        let f = dir.join(n);
        std::fs::write(&f, "#!/bin/sh\n").unwrap();
        let mut perms = std::fs::metadata(&f).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
        std::fs::set_permissions(&f, perms).unwrap();
    }
    let asked = std::sync::Mutex::new(vec![]);
    let version = |p: &Path| {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        asked.lock().unwrap().push(name.clone());
        let banner = match name.as_str() {
            "clang" | "clang-old" => "clang version 18.1.3",
            "clang-apple" => "Apple clang version 22.1.8",
            _ => "clang version 22.1.8",
        };
        crate::clang_probe::judge(banner)
    };
    let compiles = |p: &Path, _: &str| match p.ends_with("clang-broken") {
        true => Err("no target".to_string()),
        false => Ok(()),
    };
    let mut list: Vec<PathBuf> = names.iter().map(|n| dir.join(n)).collect();
    list.insert(1, dir.join("clang")); // The same file twice is asked once.
    list.push(dir.join("missing"));
    let found = of_version(list.clone(), "22.1.8", None, &version, &compiles).unwrap();
    assert_eq!(found.path, dir.join("clang-22"));
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "clang",
            "clang-old",
            "clang-apple",
            "clang-broken",
            "clang-22"
        ]
    );
    assert!(of_version(list, "22.1.9", None, &version, &compiles).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// zig's clang compiles by default, keyed by zig's version and its clang's.
#[test]
fn zig_clang_is_the_default() {
    let pick = pick_with(
        false,
        Some(zig_here),
        false,
        PIN,
        &none_pinned,
        &answers("clang version 22.1.8\n"),
    );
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
    let pick = pick_with(
        true,
        Some(never_asked),
        false,
        PIN,
        &pinned_here,
        &not_asked,
    );
    assert_eq!(pick, Pick::Search { why: None });
}

/// Without a registered zig (a library user, unit tests) the search is used, saying nothing.
#[test]
fn no_registered_zig_is_the_search() {
    assert_eq!(
        pick_with(false, None, false, PIN, &pinned_here, &not_asked),
        Pick::Search { why: None }
    );
}

/// A zig that can't be had (offline) or whose clang doesn't answer falls back to the search, with
/// why in one line.
#[test]
fn zig_failing_falls_back_to_the_search() {
    let Pick::Search { why: Some(why) } =
        pick_with(false, Some(offline), false, PIN, &none_pinned, &not_asked)
    else {
        panic!("not a fallback")
    };
    assert!(why.contains("no network"), "{why}");
    assert!(!why.contains('\n') && !why.contains("second line"), "{why}");
    let failed = |_: &Path| ZigAnswer::Failed("`zig clang --version` took too long".into());
    let Pick::Search { why: Some(why) } =
        pick_with(false, Some(zig_here), false, PIN, &none_pinned, &failed)
    else {
        panic!("not a fallback")
    };
    assert!(why.contains("took too long"), "{why}");
    let old = pick_with(
        false,
        Some(zig_here),
        false,
        PIN,
        &none_pinned,
        &answers("clang version 14.0.6"),
    );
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

/// A zig script in a directory of its own (`name`) that logs each start to `log` and answers as zig
/// 0.17.1 with clang 22.1.8; its compiles succeed if `compiles`, else fail as a damaged install's.
#[cfg(unix)]
fn fake_zig(name: &str, compiles: bool) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("velt-zig-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (zig, log) = (dir.join("zig"), dir.join("log"));
    let compile = if compiles {
        "cat >/dev/null; exit 0"
    } else {
        "echo 'error: unable to load libLLVM' >&2; exit 1"
    };
    let body = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nif [ \"$1\" = version ]; then echo 0.17.1; exit 0; fi\n\
         if [ \"$1 $2\" = 'clang --version' ]; then echo 'clang version 22.1.8'; \
         echo 'Target: x'; exit 0; fi\nif [ \"$1 $2\" = 'clang -c' ]; then {compile}; fi\nexit 1\n",
        log.display()
    );
    std::fs::write(&zig, body).unwrap();
    let mut perms = std::fs::metadata(&zig).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
    std::fs::set_permissions(&zig, perms).unwrap();
    (dir, zig, log)
}

/// What zig answers, once its clang compiled for this machine, is kept as long as the file: the
/// next build doesn't start it.
#[cfg(unix)]
#[test]
fn zig_answers_are_kept() {
    let (dir, zig, log) = fake_zig("ask", true);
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
        assert_eq!(
            starts(),
            3,
            "zig version, zig clang --version, a test compile: once"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A damaged zig, which answers `--version` but compiles nothing, is not zig's clang: the build
/// falls back to the system search, and it is asked again next time (nothing kept).
#[cfg(unix)]
#[test]
fn a_zig_that_compiles_nothing_falls_back() {
    let (dir, zig, log) = fake_zig("damaged", false);
    let memo = Memo::default();
    let answer = ask_zig(&zig, Some(&memo), Duration::from_secs(600));
    let ZigAnswer::Failed(why) = answer else {
        panic!("{answer:?}")
    };
    assert!(
        why.contains("can't compile for this machine") && why.contains("libLLVM"),
        "{why}"
    );
    ask_zig(&zig, Some(&memo), Duration::from_secs(600));
    let starts = std::fs::read_to_string(&log).map_or(0, |t| t.lines().count());
    assert_eq!(starts, 6, "asked again");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `velt doctor` with no zig installed downloads nothing: zig's clang is what the first release
/// build gets, unless a system clang of the pinned version is there.
#[test]
fn doctor_without_zig_downloads_nothing() {
    let pick = pick_with(
        false,
        Some(never_asked),
        true,
        PIN,
        &none_pinned,
        &not_asked,
    );
    assert_eq!(pick, Pick::ZigLater);
    let pick = pick_with(
        false,
        Some(never_asked),
        true,
        PIN,
        &pinned_here,
        &not_asked,
    );
    assert!(matches!(pick, Pick::Pinned(_)), "{pick:?}");
    let pick = pick_with(true, Some(never_asked), true, PIN, &pinned_here, &not_asked);
    assert_eq!(pick, Pick::Search { why: None });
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
