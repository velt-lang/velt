//! velt/fs on a JS host (wasm_goldens.rs's module): its program is main.velt here.

use crate::own_build_dir;
use crate::wasm_tools::{build_runtime, missing_tools, root};

/// A JS host has no file system: velt/fs's whole files and directories fail with `ENOTSUP`,
/// naming the call and path (std/fs/whole/none.velt, tree/none.velt), and nothing exists.
#[test]
fn files_fail_on_js_hosts() {
    let (root, target) = (root(), "wasm32-unknown-unknown");
    if let Some(missing) = missing_tools(target, "node") {
        eprintln!("note: {missing} not available; skipping velt/fs on {target}");
        return;
    }
    build_runtime(&root, target);
    let work = own_build_dir(&root, "golden-work-fs-js", target);
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "--target", target])
        .arg(root.join("crates/veltc/tests/wasm_fs/main.velt"))
        .current_dir(&work)
        .output()
        .expect("run velt");
    let _ = std::fs::remove_dir_all(&work);
    let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    assert!(
        o.status.success(),
        "exit {:?}\n{out}\n{}",
        o.status,
        String::from_utf8_lossy(&o.stderr)
    );
    let e = |call: &str, path: &str| {
        format!("ENOTSUP: operation not supported on this platform, {call} '{path}'")
    };
    let mut want = String::new();
    for (what, call, path) in [
        ("readFileSync", "open", "a.txt"),
        ("readFileBytesSync", "open", "a.txt"),
        ("writeFileSync", "open", "a.txt"),
        ("appendFileSync", "open", "a.txt"),
        ("writeFileSync of bytes", "open", "a.txt"),
        ("appendFileSync of a view", "open", "a.txt"),
        ("statSync", "stat", "a.txt"),
        ("lstatSync", "lstat", "a.txt"),
        ("readDirSync", "scandir", "d"),
        ("readDirEntriesSync", "scandir", "d"),
        ("mkdirSync", "mkdir", "d"),
        ("mkdirSync recursive", "mkdir", "d/e"),
        ("removeSync", "lstat", "d"),
    ] {
        want += &format!("{what} ENOTSUP {}\n", e(call, path));
    }
    want += &format!(
        "existsSync false\nreadFile {}\nwriteFile of bytes {}\nmkdir {}\nexists false\n",
        e("open", "b.txt"),
        e("open", "b.txt"),
        e("mkdir", "d")
    );
    assert_eq!(out, want);
}
