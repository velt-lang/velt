//! The goldens of a run with `VELT_UNITS=always`: each built from std's unit on disk, as a user's
//! debug builds are once `velt cache warm` has made it.

use std::path::{Path, PathBuf};

/// With `VELT_UNITS=always`, leaves of `files` those whose code can start from std's unit (async
/// code: `units_lowering::load`), the others being built as in any other run, and checks that
/// there is a unit.
pub fn only_from_the_unit(files: &mut Vec<PathBuf>, velt: &str, work: &Path) {
    if std::env::var_os("VELT_UNITS").is_none_or(|v| v != "always") {
        return;
    }
    unit_on_disk(velt, work);
    files.retain(|f| {
        let src = std::fs::read_to_string(f).unwrap_or_default();
        src.contains("async") || src.contains("await")
    });
}

/// A build that finds no unit is a whole-program build and says nothing: check that one starts
/// from the unit, so that the run is not of whole-program builds.
fn unit_on_disk(velt: &str, work: &Path) {
    let main = work.join("unit-on-disk.velt");
    std::fs::write(&main, "await Promise.resolve();\n").unwrap();
    let exe = work.join(format!("unit-on-disk{}", std::env::consts::EXE_SUFFIX));
    let built = (crate::no_window::command(velt).arg("build").arg("-o"))
        .arg(exe)
        .arg(&main)
        .env("VELT_UNITS_SAY", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(
        said.contains("std's unit loaded from disk"),
        "VELT_UNITS=always without std's unit in VELT_UNITS_DISK (`velt cache warm` makes it):\n{said}"
    );
}
