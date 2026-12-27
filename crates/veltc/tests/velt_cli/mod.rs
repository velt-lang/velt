//! The `velt` command of this checkout (`packages/velt-cli`) running the compiler under test, for
//! compiler tests whose packages are fetched or published: the compiler does neither itself.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::no_window;

/// `velt`, with the compiler under test as its compiler.
#[allow(dead_code)] // Each test file uses a part.
pub fn command() -> Command {
    let mut velt = no_window::command(program());
    velt.env("VELT_COMPILER", env!("CARGO_BIN_EXE_velt"));
    velt
}

/// The program, built once for all tests: each run of a test file finds it up to date.
pub fn program() -> &'static Path {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("velt-cli");
        std::fs::create_dir_all(&dir).expect("the program's directory");
        let exe = dir.join(format!("velt{}", std::env::consts::EXE_SUFFIX));
        // Tests run at the same time, each in a process of its own: one builds, the others wait.
        let lock = std::fs::File::create(dir.join(".lock")).expect("the program's lock");
        lock.lock().expect("lock the program");
        let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/velt-cli");
        let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "src/main.velt", "-o"])
            .arg(&exe)
            .current_dir(&package)
            .env_remove("VELT_CLI")
            .output()
            .expect("run the compiler");
        assert!(
            built.status.success(),
            "building packages/velt-cli: {}{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
        exe
    })
}
