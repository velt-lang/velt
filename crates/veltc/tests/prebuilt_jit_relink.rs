//! A Windows hook library (veltc `std_cache/prebuilt_jit.rs`) that imports from another
//! executable than the running `velt` (one copied from another `velt`'s cache entry) is refused
//! before it loads, which would load that executable as a second image. It is then removed from
//! the build cache and linked again: without that, every later start refused it again. So is the library of
//! std's lasting modules (`std_cache/prebuilt_lasting.rs`).

#![cfg(windows)]

use std::path::{Path, PathBuf};

mod no_window;
// The `velt dev` session only: its HTTP and signal helpers serve tests/reload.rs.
#[allow(dead_code)]
mod reload_support;
mod test_dir;

/// Calls of the trim and case modules' objects, printed once.
const PROGRAM: &str = r#"function main() {
  console.log("[" + "  x  ".trim().toUpperCase() + "]");
}
"#;

/// The hook libraries the build cache under `dir` holds.
fn libraries(dir: &Path) -> Vec<PathBuf> {
    let files = dir.join("cache/v5/stdhooklib/files");
    (std::fs::read_dir(files).into_iter().flatten().flatten())
        .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
        .map(|f| f.path())
        .filter(|p| p.extension().is_none())
        .collect()
}

/// The cache key of the stored file `path` (`files/<2 hex digits>/<62 more>`).
fn key_of(path: &Path) -> velt_build_cache::Key {
    let rest = path.file_name().unwrap().to_str().unwrap();
    let first = path
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let hex = format!("{first}{rest}");
    let mut key = [0u8; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap();
    }
    velt_build_cache::Key(key)
}

/// `velt dev -v main.velt` in `dir` until its stderr holds every one of `said` (in any order),
/// then stopped (its job ends its program): what it printed on stderr.
fn dev_until(dir: &Path, said: &[&str]) -> String {
    let cache = dir.join("cache").display().to_string();
    let env = [
        ("VELT_BUILD_CACHE", cache.as_str()),
        ("VELT_STD_OBJECT_STATS", "1"),
    ];
    let dev = reload_support::Dev::start_with_env(dir, &["-v"], &env);
    dev.wait_stdout(Default::default(), "[X]").unwrap();
    for s in said {
        dev.wait_stderr(Default::default(), s).unwrap();
    }
    dev.transcript()
}

#[test]
fn a_library_importing_from_another_executable_is_linked_again() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(dir.join("main.velt"), PROGRAM).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "-o", "filled"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_PREBUILT_HOOKS", "fill")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let linked = [
        "hook library is linked",
        "the library of std's lasting modules is linked",
    ];
    let found = [
        "std/lang/string/trim: object found",
        "std/lang/hooks/out_native: object found",
    ];
    // The first start links the libraries.
    dev_until(dir, &linked);
    let stored = libraries(dir);
    // One of each kind, by a hook it exports: the program trims a string and prints it.
    let hooks: Vec<Vec<String>> = stored.iter().map(|f| hooks_in(f)).collect();
    for hook in ["velt_hook_string_trim", "velt_hook_out_write_str"] {
        let n = hooks.iter().filter(|h| h.iter().any(|h| h == hook)).count();
        assert_eq!(n, 1, "{hook}: {stored:?} have {hooks:?}");
    }
    let to = b"velx.exe";
    for file in &stored {
        import_from(dir, file, to);
    }
    // The next start refuses them, compiles the modules in, and links the libraries again.
    let refused = [
        "hook modules are compiled in: their library imports from `velx.exe`",
        "lasting modules are compiled in: their library imports from `velx.exe`",
    ];
    let said = dev_until(dir, &[refused, linked].concat());
    assert_eq!(said.matches("it is linked again").count(), 2, "{said}");
    // The refusal names the running executable, which a renamed `velt` makes another name.
    assert!(said.contains("not from this `velt.exe`"), "{said}");
    assert!(!found.iter().any(|f| said.contains(f)), "{said}");
    for file in &stored {
        let relinked = std::fs::read(file).unwrap();
        assert!(
            !relinked.windows(to.len()).any(|w| w == to),
            "{} imports from velx.exe still",
            file.display()
        );
    }
    // The one after loads them.
    let said = dev_until(dir, &found);
    assert!(!said.contains("imports from"), "{said}");
}

/// The names of hooks in the library `file`.
fn hooks_in(file: &Path) -> Vec<String> {
    let image = std::fs::read(file).unwrap();
    let names = image.split(|&b| !(b.is_ascii_alphanumeric() || b == b'_'));
    let mut hooks: Vec<String> = names
        .filter(|n| n.starts_with(b"velt_hook_"))
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect();
    hooks.sort();
    hooks.dedup();
    hooks
}

/// The library `stored` in the build cache under `dir` imports from executable `to`, not from `velt.exe`.
fn import_from(dir: &Path, stored: &Path, to: &[u8; 8]) {
    // Its import of `velt.exe` renamed to another executable's (same length), stored as the
    // cache entry, which its check then passes.
    let image = std::fs::read(stored).unwrap();
    let from = b"velt.exe";
    let n = image.windows(from.len()).filter(|w| w == from).count();
    assert!(n >= 1, "the library names no velt.exe");
    let mut other = image.clone();
    let mut at = 0;
    while let Some(i) = other[at..].windows(from.len()).position(|w| w == from) {
        other[at + i..at + i + from.len()].copy_from_slice(to);
        at += i + from.len();
    }
    let copied = dir.join("other-velt-library");
    std::fs::write(&copied, &other).unwrap();
    let cache = velt_build_cache::Cache::new(&dir.join("cache"), u64::MAX);
    let key = key_of(stored);
    // The link says `is linked` before its process exits, and a host that opened the library
    // has just been killed: Windows keeps the file in use until both are gone, and refuses to
    // remove it until then.
    // timing: a limit on a release that never comes, which only a process left running reaches.
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !cache.remove_file("stdhooklib", &key) {
        assert!(
            std::time::Instant::now() < limit,
            "the library stays in use: {}",
            stored.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(cache.put_file("stdhooklib", &key, &copied));
}
