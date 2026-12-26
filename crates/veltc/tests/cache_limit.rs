//! The build cache stays under `$VELT_BUILD_CACHE_SIZE` whatever command adds to it (#5702): a
//! `velt check`, which links nothing, collects too.

use std::time::{Duration, SystemTime};

use velt_build_cache::Cache;

mod no_window;
mod test_dir;

#[test]
fn a_check_leaves_the_cache_under_its_limit() {
    const LIMIT: u64 = 48 << 20;
    let dir = test_dir::TestDir::new();
    let root = dir.path().join("cache");
    // More than the limit, last used a week ago.
    let old = Cache::new(&root, u64::MAX);
    for n in 0..80u32 {
        old.put("llvm", &n.to_le_bytes(), &vec![n as u8; 1 << 20]);
    }
    let week = SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
    let mut dirs = vec![root.clone()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let file = std::fs::File::options().write(true).open(path).unwrap();
                file.set_modified(week).unwrap();
            }
        }
    }
    assert!(old.usage().bytes > LIMIT);
    // As a velt that kept no count leaves it.
    let layouts = std::fs::read_dir(&root).unwrap();
    let mut counts = layouts.map(|e| e.unwrap().path().join("size"));
    std::fs::remove_file(counts.find(|p| p.exists()).unwrap()).unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, "console.log(1);\n").unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(&main)
        .env("VELT_HOME", dir.path().join("home"))
        .env("VELT_BUILD_CACHE", &root)
        .env("VELT_BUILD_CACHE_SIZE", "48M")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let used = Cache::new(&root, LIMIT).usage().bytes;
    assert!(used <= LIMIT, "{used} bytes");
    assert!(used > 0, "what the check stored stays");
}

/// `velt clean --cache` leaves nothing of what builds write into a cache a user named: a file it
/// doesn't know would keep the directory from ever being marked, and so collected, again (#7130).
#[test]
fn a_clean_removes_all_that_builds_wrote() {
    let dir = test_dir::TestDir::new();
    let root = dir.path().join("cache");
    let main = dir.path().join("main.velt");
    // Its reader is generated: a source generator's host is built, first of all.
    let src = "interface P { x: number; }\nconst p = JSON.parse<P>(\"{\\\"x\\\":1}\");\nconsole.log(p.x);\n";
    std::fs::write(&main, src).unwrap();
    let velt = |args: &[&str]| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(dir.path())
            .env("VELT_HOME", dir.path().join("home"))
            .env("VELT_BUILD_CACHE", &root)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {err}");
        err
    };
    velt(&["check", "main.velt"]);
    velt(&["run", "main.velt"]);
    velt(&["build", "--release", "main.velt"]);
    assert!(root.join(velt_build_cache::MARKER).exists());
    velt(&["clean", "--cache"]);
    let left: Vec<_> = (std::fs::read_dir(&root).into_iter().flatten())
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}
