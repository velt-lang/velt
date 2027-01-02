//! An installation as `scripts/install.sh` leaves it: the launcher, which a user starts, and one
//! toolchain, whose `velt` it runs, which runs the compiler under test.

use std::path::{Path, PathBuf};

use crate::{installed, no_window, velt_cli};

const SUFFIX: &str = std::env::consts::EXE_SUFFIX;

/// The launcher under `root`, and one toolchain, linked as `dev`. `None` without the runtime library.
pub fn install(root: &Path) -> Option<PathBuf> {
    let prefix = installed::install(root)?;
    let velt = prefix.join("bin").join(format!("velt{SUFFIX}"));
    std::fs::copy(velt_cli::program(), velt).unwrap();
    // One small program to warm with: the rest of a warm-up takes minutes.
    let warm = prefix.join("share/velt/warm");
    std::fs::create_dir_all(&warm).unwrap();
    std::fs::write(warm.join("hi.velt"), "console.log(1);\n").unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::create_dir_all(root.join("links")).unwrap();
    std::fs::write(root.join("links/dev"), prefix.display().to_string()).unwrap();
    let launcher = root.join("bin").join(format!("velt{SUFFIX}"));
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/velt-launcher");
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "src/main.velt", "-o"])
        .arg(&launcher)
        .current_dir(package)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    Some(launcher)
}
