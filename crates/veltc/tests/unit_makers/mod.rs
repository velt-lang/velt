//! For the tests that wait for a unit made in the background.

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
