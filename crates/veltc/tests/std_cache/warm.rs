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

/// Without warm-up programs the cache is not warm, whatever else was made: the command says which
/// directory is missing and what to set, and fails.
#[test]
fn a_warm_up_without_programs_says_what_to_set() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let warm = |share: Option<&std::path::Path>| {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["cache", "warm"]).current_dir(dir);
        cmd.env("VELT_UNITS", "off").env_remove("VELT_SHARE");
        cmd.env("VELT_BUILD_CACHE", dir.join("cache"));
        // A std on its own, as a copied compiler is given one.
        cmd.env("VELT_STD", dir.join("std"));
        if let Some(share) = share {
            cmd.env("VELT_SHARE", share);
        }
        let out = cmd.output().unwrap();
        (out.status.code(), text(&out.stderr))
    };
    std::fs::create_dir(dir.join("std")).unwrap();
    let share = dir.join("elsewhere");
    let named = share.join("warm").display().to_string();
    for (share, missing) in [(None, "`share/velt/warm`"), (Some(&*share), &*named)] {
        let (code, said) = warm(share);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains("the build cache is not warm"), "{said}");
        assert!(said.contains(missing), "{said}");
        assert!(said.contains("Set VELT_SHARE"), "{said}");
    }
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

/// A program that fails because the disk is full is no program that doesn't compile: the next warm-up
/// builds it. Files may be 4 MB here, as on a disk with no more room, which the program whose text is
/// longer doesn't get by with, and the small one does.
#[cfg(unix)]
#[test]
fn a_warm_up_without_room_is_made_again() {
    use std::os::unix::process::CommandExt;
    const MOST: libc::rlim_t = 4 << 20;
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let cache = dir.join("cache");
    std::fs::create_dir_all(dir.join("share/warm")).unwrap();
    std::fs::write(dir.join("share/warm/a.velt"), PROGRAM).unwrap();
    let long = format!("console.log(\"{}\".length);\n", "long ".repeat(1 << 20));
    std::fs::write(dir.join("share/warm/b.velt"), long).unwrap();
    let warm = |full: bool| {
        let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["cache", "warm"])
            .current_dir(dir)
            .env("VELT_UNITS", "off")
            .env("VELT_BUILD_CACHE", &cache)
            .env("VELT_SHARE", dir.join("share"));
        if full {
            // SAFETY: both calls are async-signal-safe and touch no memory of the parent.
            unsafe {
                cmd.pre_exec(|| {
                    let most = libc::rlimit {
                        rlim_cur: MOST,
                        rlim_max: MOST,
                    };
                    // A write past it fails then, and doesn't end the process.
                    libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
                    libc::setrlimit(libc::RLIMIT_FSIZE, &most);
                    Ok(())
                });
            }
        }
        let out = cmd.output().unwrap();
        (out.status.success(), text(&out.stderr))
    };
    let (fine, err) = warm(true);
    assert!(!fine && err.contains("is the disk full?"), "{err}");
    let (fine, err) = warm(false);
    assert!(fine && !err.contains("warm for this velt already"), "{err}");
    let (_, err) = warm(false);
    assert!(err.contains("warm for this velt already"), "{err}");
}

/// The warm-up's server, which uses std alone, keeps what a first build of a server needs of std: that
/// finds more than half of its functions. The rest are the package's that it serves with, which no
/// toolchain has.
#[test]
fn a_server_s_first_build_finds_what_the_warm_up_kept_of_std() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (cache, share) = (dir.join("cache"), dir.join("toolchain/share/velt"));
    // One of them, for the time it takes.
    let users = share.join("warm/users");
    std::fs::create_dir_all(&users).unwrap();
    let server = repo.join("share/velt/warm/users/server.velt");
    std::fs::copy(server, users.join("server.velt")).unwrap();
    let package = repo.join("packages/http-server");
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    let package = package.canonicalize().unwrap();
    let uses = format!(
        "import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{\n  \
         name: \"app\",\n  version: \"0.1.0\",\n  \
         dependencies: {{ \"velt/net/http/server\": {{ path: {:?} }} }},\n}};\n",
        package.to_string_lossy()
    );
    std::fs::write(app.join("package.velt"), uses).unwrap();
    std::fs::copy(repo.join("examples/http_hello.velt"), app.join("main.velt")).unwrap();
    let velt = |args: &[&str]| {
        let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(&app)
            .env("VELT_UNITS", "off")
            .env("VELT_BUILD_CACHE", &cache)
            .env("VELT_SHARE", &share)
            .output()
            .unwrap();
        let err = text(&out.stderr);
        assert!(out.status.success(), "{err}");
        err
    };
    velt(&["cache", "warm"]);
    let built = velt(&["build", "--timings", "main.velt", "-o", "app"]);
    // `(5394 of 5882 functions from the build cache; …)`
    let counts = built.split_once(" functions from the build cache");
    let counts = counts.and_then(|(before, _)| before.rsplit_once('(')?.1.split_once(" of "));
    let (found, all) = counts.unwrap_or_else(|| panic!("no counts: {built}"));
    let (found, all): (usize, usize) = (found.parse().unwrap(), all.parse().unwrap());
    assert!(found * 100 >= all * 55, "{found} of {all}: {built}");
}
