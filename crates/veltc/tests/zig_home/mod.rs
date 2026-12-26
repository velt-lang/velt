//! The `VELT_HOME` of a test that builds C sources: its own, but for zig's cache, which every test
//! of the machine shares. The first link for a target makes its C runtime there, minutes for
//! Windows; with a cache per test each one made it again.

use std::path::{Path, PathBuf};

/// `dir/home`, made with zig's cache in it a link to the shared one.
pub fn home(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    let shared = std::env::temp_dir().join("velt-test-c-sources-zig-cache");
    std::fs::create_dir_all(&shared).unwrap();
    let zig = home.join("cache").join("zig");
    std::fs::create_dir_all(&zig).unwrap();
    // Where `velt` has it (crates/vpm/src/native/c_build.rs).
    let cache = zig.join("build-cache");
    // A test may ask for its home again.
    if !cache.exists() {
        link(&shared, &cache);
    }
    // A cache that isn't the shared one would only be slow, and nobody would see it.
    assert_eq!(
        cache.canonicalize().unwrap(),
        shared.canonicalize().unwrap(),
        "zig's cache of this test is not the shared one"
    );
    home
}

#[cfg(unix)]
fn link(shared: &Path, cache: &Path) {
    std::os::unix::fs::symlink(shared, cache).unwrap();
}

/// A junction: a symbolic link needs a right that a user of Windows doesn't have by default.
#[cfg(windows)]
fn link(shared: &Path, cache: &Path) {
    let o = crate::no_window::command("cmd")
        .args(["/d", "/c", "mklink", "/J"])
        .args([cache, shared])
        .output()
        .unwrap();
    assert!(o.status.success(), "mklink /J: {o:?}");
}
