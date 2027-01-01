use super::super::watch::SETTLE;
use super::*;
use std::time::{Duration, Instant};

/// The watcher reports no change for a while. It polls before each deadline check, so a
/// descheduled thread still polls once after a change would have settled.
fn stays_quiet(watcher: &mut Watcher) {
    let deadline = Instant::now() + SETTLE * 3;
    loop {
        assert!(watcher.poll().is_none(), "nothing changed");
        if Instant::now() > deadline {
            break;
        }
        std::thread::sleep(POLL);
    }
}

/// The watcher reports a change within a few seconds.
fn reports_a_change(watcher: &mut Watcher) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if watcher.poll().is_some() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(POLL);
    }
}

/// The report of a process that ends at once is heard, whenever it comes: before its end is seen, or after.
#[test]
fn a_report_that_comes_with_the_end_is_heard() {
    let (tell, reports) = std::sync::mpsc::channel();
    // While it is asked whether the process ended, as the wait for the report is over.
    let ends = || {
        tell.send("the files it read").unwrap();
        Some(1)
    };
    assert_eq!(heard(&reports, ends), Ok("the files it read"));
    // The thread that reads the channel has yet to take it.
    let late = tell.clone();
    let ends = move || {
        std::thread::spawn(move || late.send("later").unwrap());
        Some(1)
    };
    assert_eq!(heard(&reports, ends), Ok("later"));
    assert_eq!(heard(&reports, || None), Err(None));
    assert_eq!(heard(&reports, || Some(3)), Err(Some(3)));
}

/// Every file under `dir`.
fn files_in(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_in(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// A lockfile written just before `velt dev` started (`velt add`, `velt run`) was not saved
/// during the first build: no second build follows it (#733: that build reported
/// `hot-swapped 0 functions` after a later edit and left the old code running).
/// A version that panics 1.2 s after each start (past a second, short of a stable run) backs off
/// like one that panics as it starts, instead of restarting in a loop; one that ran 10 s or more
/// restarts at once and the count starts over (#2877 review).
#[test]
fn a_version_panicking_soon_after_each_start_backs_off() {
    let soon = Some(Duration::from_millis(1200));
    let mut quick = 0;
    let mut delays = vec![];
    for _ in 0..7 {
        let (q, delay) = super::after_panic(soon, quick);
        quick = q;
        delays.push(delay.as_secs());
    }
    assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
    assert_eq!(super::after_panic(None, 0), (1, Duration::from_secs(1)));
    let stable = Some(Duration::from_secs(10));
    assert_eq!(super::after_panic(stable, quick), (0, Duration::ZERO));
    // The retried request that panics right after that restart costs a second.
    assert_eq!(super::after_panic(soon, 0), (1, Duration::from_secs(1)));
}

#[test]
fn quick_panics_restart_after_a_doubling_delay() {
    let secs = |quick| super::panics::restart_delay(quick).as_secs();
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 6, 7].map(secs),
        [0, 1, 2, 4, 8, 16, 30, 30]
    );
    assert_eq!(secs(u32::MAX), 30, "no overflow however many");
}

#[test]
fn a_recent_lockfile_needs_no_second_build() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join(vpm::manifest::MANIFEST_FILE),
        "export const pkg: Package = { name: \"app\", version: \"0.1.0\" };\n",
    )
    .unwrap();
    let main = root.join("main.velt");
    std::fs::write(&main, "function main() {}\n").unwrap();
    std::fs::write(root.join(vpm::lockfile::LOCK_FILE), "{}\n").unwrap();
    let input = Some(main.as_path());
    let mut watcher = first_watcher(Watcher::new(false), input, None);
    let snapshot = watcher.snapshot();
    // What the first build read.
    let read = std::iter::once(main.clone()).chain(manifest_files(input));
    watcher.set(read, &snapshot);
    stays_quiet(&mut watcher);
}

/// A package of one source file, as `velt add` and `velt install` leave it.
fn write_package(root: &Path, name: &str, source: &str, dependencies: &str) {
    std::fs::create_dir_all(root.join("src")).unwrap();
    let manifest = format!(
        "export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", dependencies: {{ {dependencies} }} }};\n"
    );
    std::fs::write(root.join(vpm::manifest::MANIFEST_FILE), manifest).unwrap();
    std::fs::write(root.join(source), "export function run() {}\n").unwrap();
}

/// `velt add util` and right away `velt dev`: the package fetched into the cache moments
/// before the first build was not saved during it, so no second build follows. An edit to a
/// cached file after the first build still counts.
#[test]
fn a_package_fetched_just_before_needs_no_second_build() {
    let dir = tempfile::tempdir().unwrap();
    // `velt add util`: the manifest, the lockfile and the package in the cache.
    let cache = dir.path().join("home/cache");
    let cached = cache.join("util-0.1.0");
    write_package(&cached, "util", "src/lib.velt", "");
    let app = dir.path().join("app");
    write_package(&app, "app", "src/main.velt", "util: \"0.1.0\"");
    std::fs::write(app.join(vpm::lockfile::LOCK_FILE), "{}\n").unwrap();
    let mut fetched = vec![];
    files_in(&cached, &mut fetched);
    assert!(!fetched.is_empty(), "nothing in {}", cached.display());

    // `velt dev`: the first build reads the program, the package and the manifest.
    let main = app.join("src").join("main.velt");
    let input = Some(main.as_path());
    let first_build = |watcher: &mut Watcher| {
        let snapshot = watcher.snapshot();
        let read = std::iter::once(main.clone())
            .chain(fetched.iter().cloned())
            .chain(manifest_files(input));
        watcher.set(read, &snapshot);
    };
    let mut watcher = first_watcher(Watcher::new(false), input, Some(&cache));
    first_build(&mut watcher);
    stays_quiet(&mut watcher);

    // An edit there afterwards (another length, so any clock sees it) is a change.
    let lib = fetched
        .iter()
        .find(|f| vpm::sources::is_source_file(f))
        .unwrap();
    std::fs::write(
        lib,
        "export function changed() {}\n// edited in the cache\n",
    )
    .unwrap();
    assert!(
        reports_a_change(&mut watcher),
        "edited after the first build"
    );

    // Without the cache known as written once, a second build follows (the files are
    // recent and the snapshot doesn't cover them): what this test guards against.
    let mut watcher = first_watcher(Watcher::new(false), input, None);
    first_build(&mut watcher);
    assert!(
        reports_a_change(&mut watcher),
        "recent files count as saved"
    );
}

/// A program with a path dependency and no lockfile yet: the install writes the lockfile.
/// Done before the watcher is seeded (`settle_lockfile`), the first build sees it as it
/// was, and no second build follows; written by the first build itself, it looks saved
/// during it, and the program is built (and restarted) again right after starting.
#[test]
fn a_lockfile_the_install_writes_needs_no_second_build() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    write_package(&app, "app", "src/main.velt", "util: { path: \"../util\" }");
    let lock = app.join(vpm::lockfile::LOCK_FILE);
    let main = app.join("src").join("main.velt");
    let input = Some(main.as_path());
    // `velt install`, which writes a lockfile only when it would change.
    let install = || {
        if !lock.exists() {
            std::fs::write(&lock, "{}\n").unwrap();
        }
    };
    let first_build = |watcher: &mut Watcher, installs: bool| {
        let snapshot = watcher.snapshot();
        if installs {
            install();
        }
        let read = std::iter::once(main.clone()).chain(manifest_files(input));
        watcher.set(read, &snapshot);
    };

    // The fix: installed first, then watched.
    install();
    assert!(lock.is_file());
    let mut watcher = first_watcher(Watcher::new(false), input, None);
    first_build(&mut watcher, true);
    stays_quiet(&mut watcher);

    // Without it: the first build writes the lockfile, which counts as a change.
    std::fs::remove_file(&lock).unwrap();
    let mut watcher = first_watcher(Watcher::new(false), input, None);
    first_build(&mut watcher, true);
    assert!(
        reports_a_change(&mut watcher),
        "the lockfile the build wrote"
    );
}

/// A save that changed no code says so; the number stays where scripts read it.
#[test]
fn a_swap_of_nothing_says_the_code_is_the_same() {
    assert_eq!(
        super::swapped(0),
        "hot-swapped 0 functions (the code is the same)"
    );
    assert_eq!(super::swapped(1), "hot-swapped 1 function");
    assert_eq!(super::swapped(12), "hot-swapped 12 functions");
}
