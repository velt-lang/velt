//! `velt cache warm`: what it stores for debug and release builds, and its marker.
//!
//! The std cache's builds turn prebuilt hook modules off (`VELT_PREBUILT_HOOKS=0`;
//! `prebuilt_hooks.rs` tests them): a fill that misses one loads the module, compiles its
//! functions there and stores the module's object, which the next build links instead of loading
//! the module, so it would find fewer functions than the fill compiled (`toFixed` reaches
//! `number_digits`). A build after `velt cache warm`, which runs with them on, turns them on again.

use super::*;

/// `velt cache warm` is what stores objects for debug builds; a build of the same program then
/// compiles none of them.
#[test]
fn the_warm_up_stores_what_debug_builds_link() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let share = dir.join("share");
    std::fs::create_dir_all(share.join("warm")).unwrap();
    std::fs::write(share.join("warm/a.velt"), PROGRAM).unwrap();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    let warm = (cmd.args(["cache", "warm"]))
        .current_dir(dir)
        .env("VELT_UNITS", "off")
        .env("VELT_BUILD_CACHE", &cache)
        .env("VELT_SHARE", &share)
        .output()
        .unwrap();
    assert!(warm.status.success(), "{}", text(&warm.stderr));
    assert!(!entries(&cache).is_empty(), "{}", text(&warm.stderr));
    let built = debug_build(dir, "a.velt", "a", &cache, &[]);
    let (found, compiled) = counts(&built);
    assert!(found > 0 && compiled == 0, "{}", text(&built.stderr));
    assert_eq!(run(dir, "a"), OUTPUT);
}

/// A warm-up program that fails doesn't make the next warm-up build every program again: the
/// marker is written with what failed, and the next run returns at once.
#[test]
fn a_failed_warm_up_program_is_not_warmed_again() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let share = dir.join("share");
    std::fs::create_dir_all(share.join("warm")).unwrap();
    std::fs::write(share.join("warm/a.velt"), PROGRAM).unwrap();
    std::fs::write(share.join("warm/b.velt"), "function main() { let }\n").unwrap();
    let warm = || {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        (cmd.args(["cache", "warm"]))
            .current_dir(dir)
            .env("VELT_UNITS", "off")
            .env("VELT_BUILD_CACHE", &cache)
            .env("VELT_SHARE", &share)
            .output()
            .unwrap()
    };
    let first = warm();
    let err = text(&first.stderr);
    assert!(!first.status.success(), "{err}");
    assert!(err.contains("b.velt"), "{err}");
    assert!(!entries(&cache).is_empty(), "a.velt warmed: {err}");
    let second = warm();
    let err = text(&second.stderr);
    assert!(second.status.success(), "{err}");
    assert!(err.contains("warm for this velt already"), "{err}");
}

/// A process group a test started, killed at its end, also when it fails.
#[cfg(unix)]
struct Group(libc::pid_t);

#[cfg(unix)]
impl Group {
    fn signal(&self, signal: libc::c_int) {
        // SAFETY: a signal to the group of a child that is not waited for yet.
        unsafe { libc::kill(-self.0, signal) };
    }
}

#[cfg(unix)]
impl Drop for Group {
    fn drop(&mut self) {
        self.signal(libc::SIGKILL);
    }
}

/// A build beside a warm-up doesn't wait for it: with the warm-up stopped in the middle of each
/// of its steps (its whole process group, so nothing it holds is given back), a build in the same
/// cache goes through.
#[cfg(unix)]
#[test]
fn a_build_beside_a_warm_up_waits_for_nothing() {
    use std::os::unix::process::CommandExt;
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    let share = dir.join("share");
    std::fs::create_dir_all(share.join("warm")).unwrap();
    std::fs::write(share.join("warm/a.velt"), PROGRAM).unwrap();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    let mut warm = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["cache", "warm"])
        .current_dir(dir)
        .env("VELT_UNITS", "off")
        .env("VELT_BUILD_CACHE", &cache)
        .env("VELT_SHARE", &share)
        .process_group(0)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let group = Group(warm.id() as libc::pid_t);
    let mut beside = 0;
    while warm.try_wait().unwrap().is_none() && beside < 8 {
        group.signal(libc::SIGSTOP);
        debug_build(dir, "a.velt", &format!("a{beside}"), &cache, &[]);
        group.signal(libc::SIGCONT);
        // Not stopped, a build takes the time the warm-up needs to come to its next step.
        debug_build(dir, "a.velt", "between", &cache, &[]);
        beside += 1;
    }
    drop(group);
    let _ = warm.wait();
    assert!(beside > 1, "the warm-up ended before a build ran beside it");
    assert_eq!(run(dir, "a0"), OUTPUT);
}

/// `velt cache warm` is seconds of work: nothing for WebAssembly, and no program of `all.txt`. A warm-up with `--all` does those after it, and counts for one without.
#[test]
fn the_warm_up_leaves_the_rest_to_all() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let warm_dir = dir.join("share/warm");
    std::fs::create_dir_all(&warm_dir).unwrap();
    std::fs::write(warm_dir.join("a.velt"), PROGRAM).unwrap();
    // Only `--all` would find that it doesn't compile.
    std::fs::write(warm_dir.join("more.velt"), "function main() { let }\n").unwrap();
    std::fs::write(warm_dir.join("all.txt"), "# more\nmore.velt\n").unwrap();
    let warm = |cache: &str, more: &[&str]| {
        let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["cache", "warm"])
            .args(more)
            .current_dir(dir)
            .env("VELT_UNITS", "off")
            .env("VELT_BUILD_CACHE", dir.join(cache))
            .env("VELT_SHARE", dir.join("share"))
            .env_remove("VELT_STD_OBJECT")
            .output()
            .unwrap();
        (out.status.success(), text(&out.stderr))
    };
    let (ok, err) = warm("cache", &[]);
    assert!(ok && err.contains("with 1 programs"), "{err}");
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    let built = debug_build(dir, "a.velt", "a", &dir.join("cache"), &[]);
    let (found, compiled) = counts(&built);
    assert!(found > 0 && compiled == 0, "{}", text(&built.stderr));

    let (ok, err) = warm("cache", &["--all"]);
    assert!(!ok && err.contains("more.velt"), "{err}");
    let (ok, err) = warm("other", &["--all"]);
    assert!(!ok && err.contains("more.velt"), "{err}");
    let (ok, err) = warm("other", &[]);
    assert!(ok && err.contains("warm for this velt already"), "{err}");
}

/// Objects the cache doesn't take (here as their directory is a file; a full disk) are no warm-up
/// done: it says so, and the next one, with room, makes them.
#[test]
fn a_warm_up_whose_objects_are_not_stored_is_made_again() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let warm = |cache: &Path| {
        crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["cache", "warm"])
            .current_dir(dir)
            .env("VELT_UNITS", "off")
            .env("VELT_BUILD_CACHE", cache)
            .env("VELT_SHARE", dir.join("share"))
            .env_remove("VELT_STD_OBJECT")
            .output()
            .unwrap()
    };
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/a.velt"), PROGRAM).unwrap();
    std::fs::write(dir.join("a.velt"), PROGRAM).unwrap();
    // Where a cache keeps them.
    let other = dir.join("other");
    debug_build(dir, "a.velt", "a", &other, &[("VELT_STD_OBJECT_FILL", "1")]);
    let stored = entries(&other);
    let kept = (stored[0].ancestors())
        .find(|p| p.file_name().is_some_and(|n| n == "stdfn"))
        .unwrap();
    let cache = dir.join("cache");
    let at = cache.join(kept.strip_prefix(&other).unwrap());
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, "in the way").unwrap();

    let first = warm(&cache);
    let err = text(&first.stderr);
    assert!(!first.status.success(), "{err}");
    assert!(
        err.contains("could not be stored in the build cache"),
        "{err}"
    );
    std::fs::remove_file(&at).unwrap();
    let second = warm(&cache);
    let err = text(&second.stderr);
    assert!(second.status.success(), "{err}");
    assert!(!err.contains("warm for this velt already"), "{err}");
    assert!(!entries(&cache).is_empty(), "{err}");
}
