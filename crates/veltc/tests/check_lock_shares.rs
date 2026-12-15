//! A closure capture that shares a `Mutex` held by value is refused by `velt check` as by
//! `velt build` (#4882): lowering refuses the share while building, and sema's `lock_copies`
//! reports it to a check too. The golden harness runs `velt build` only, so this runs `velt check`
//! on the error golden and on the lock captures both accept.

use std::path::Path;

use no_window::command;

mod no_window;

fn golden(rel: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden/std")
        .join(rel)
}

/// `velt check` of `file`: its exit status and stderr.
fn check(file: &Path) -> (bool, String) {
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(file)
        .current_dir(file.parent().unwrap())
        .output()
        .unwrap();
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn a_check_refuses_a_capture_sharing_a_mutex_held_by_value() {
    let file = golden("errors/lock_capture_shared.velt");
    let (ok, err) = check(&file);
    assert!(!ok, "velt check accepted it:\n{err}");
    let want = std::fs::read_to_string(file.with_extension("err"))
        .unwrap()
        .replace("\r\n", "\n");
    for line in want.lines().filter(|l| !l.trim().is_empty()) {
        assert!(err.contains(line), "missing `{line}` in:\n{err}");
    }
}

#[test]
fn a_check_accepts_the_lock_captures_a_build_accepts() {
    let (ok, err) = check(&golden("lock_capture_kept.velt"));
    assert!(ok, "{err}");
}
