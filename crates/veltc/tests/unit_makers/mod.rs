//! For the tests that wait for a unit made in the background.

// Not every test that has this module needs all of it.
#![allow(dead_code)]

use std::path::Path;
use std::process::Command;

/// Makers that `cmd` starts have the priority of any process: at the lowest they get only the time
/// that others leave, which beside a full run of the tests may be next to none.
pub fn at_work_under_load(cmd: &mut Command) -> &mut Command {
    cmd.env("VELT_UNDER_LOAD", "1")
}

/// What there is to see of the makers of the units in `units`, for a test that gives up on one: does
/// one hold the lock, the files, and what the marks say.
pub fn state(units: &Path) -> String {
    let lock = std::fs::File::open(units.join("making.lock")).map(|f| f.try_lock());
    let mut text = match lock {
        Ok(Err(std::fs::TryLockError::WouldBlock)) => "a maker holds the lock".to_string(),
        Ok(Ok(())) => "no maker holds the lock".to_string(),
        Ok(Err(e)) => format!("the lock: {e}"),
        Err(e) => format!("no lock: {e}"),
    };
    for entry in std::fs::read_dir(units).into_iter().flatten().flatten() {
        let age = (entry.metadata().and_then(|m| m.modified()).ok()).and_then(|m| m.elapsed().ok());
        let bytes = entry.metadata().map_or(0, |m| m.len());
        let age = age.unwrap_or_default().as_secs();
        let name = entry.file_name();
        text += &format!("\n  {}: {bytes} bytes, {age} s old", name.display());
        if entry.path().extension().is_some_and(|x| x == "mark") {
            text += &format!(", {:?}", std::fs::read_to_string(entry.path()));
        }
    }
    text
}

/// Waits until nobody makes anything of packages in the build cache `cache`: the maker of a unit with
/// packages goes on, once the unit is there and its mark gone, with what else programs use of them. For a
/// test's end, before its directory goes. The system takes the lock back however the maker ends.
pub fn ended(cache: &Path) {
    let start = std::time::Instant::now();
    let lock = cache.join("warm").join("packages.lock");
    // Without the file none began.
    while std::fs::File::open(&lock).is_ok_and(|f| f.try_lock().is_err()) {
        let waited = start.elapsed().as_secs();
        assert!(waited < 240, "a maker goes on with the packages");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Does a warm-up of the build cache `cache` work now? One in the background has its lock from its start to
/// its end.
pub fn warms(cache: &Path) -> bool {
    let all = std::fs::read_dir(cache.join("warm"))
        .into_iter()
        .flatten()
        .flatten();
    all.map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "lock"))
        .any(|p| std::fs::File::open(p).is_ok_and(|f| f.try_lock().is_err()))
}

/// Waits until no warm-up works in the build cache `cache`. For a test's end, before its directory goes.
pub fn warm_up_ended(cache: &Path) {
    let start = std::time::Instant::now();
    while warms(cache) {
        let waited = start.elapsed().as_secs();
        assert!(waited < 240, "a warm-up goes on");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
