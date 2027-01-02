//! The order of a release program's functions on Linux: the ones a program runs to start, to
//! serve requests and to idle (std's start, scheduler, reactor and heap, mimalloc, the HTTP server
//! package's accept and parse paths) go first in `.text`, in the order they first run. The kernel
//! maps the 64 KiB around each page of the program a fault reads (fault-around): scattered over
//! `.text`, the 87 KB an idle hello server runs made 1.3 MB of it resident; next to each other,
//! about 200 KB. One that runs and is not listed costs the 64 KiB around it, so the list has what
//! an ordinary application's server runs, on several workers.
//!
//! The list (`startup_order/linux.txt`) is lld's `--symbol-ordering-file`, made by
//! `bench/startup_order/gen.sh` from a trace of the HTTP hello server and one of a small
//! application. It needs a section per function, which the LLVM backend gives Linux objects
//! (`-ffunction-sections`). Only lld gets it, the bundled lld or the system's (`cc
//! -fuse-ld=lld`): mold and GNU ld link as before. A name the program doesn't have is skipped
//! without a warning (`--no-warn-symbol-ordering`), so a list older than the code it names only
//! orders less.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::{LinkRequest, TargetOs};

/// The function names, one a line.
const LINUX: &str = include_str!("../startup_order/linux.txt");

/// The list written for one link, beside the program it links; removed when dropped.
pub(crate) struct OrderFile {
    path: PathBuf,
}

impl Drop for OrderFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl OrderFile {
    /// lld's arguments for the list; `wl` passes them through the `cc` driver (`-Wl,`).
    pub(crate) fn lld_args(&self, wl: bool) -> Vec<OsString> {
        let prefix = if wl { "-Wl," } else { "" };
        let mut file = OsString::from(format!("{prefix}--symbol-ordering-file="));
        file.push(&self.path);
        vec![file, format!("{prefix}--no-warn-symbol-ordering").into()]
    }
}

/// The list for `req`'s link, written beside its output: for a release link for Linux. `None`
/// otherwise, and where it cannot be written (the link then goes on without it).
pub(crate) fn file(req: &LinkRequest, os: TargetOs) -> Option<OrderFile> {
    if !req.release || os != TargetOs::Linux {
        return None;
    }
    write_beside(req.output, LINUX)
}

/// `names` in a new file next to `output`, named after it.
fn write_beside(output: &Path, names: &str) -> Option<OrderFile> {
    let mut name = OsString::from(".");
    name.push(output.file_name()?);
    name.push(".startup-order");
    let path = output.with_file_name(name);
    std::fs::write(&path, names).ok()?;
    Some(OrderFile { path })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_names_functions_one_a_line() {
        let names: Vec<&str> = LINUX.lines().collect();
        assert!(names.len() > 100, "{} names", names.len());
        assert!(names
            .iter()
            .all(|n| !n.is_empty() && !n.contains(char::is_whitespace)));
        // std's start and its scheduler's loop are in it.
        assert!(names.iter().any(|n| n.starts_with("_V3stdP4langP5hooksP")));
    }

    #[test]
    fn only_a_release_link_for_linux_gets_it_and_it_goes_after_the_link() {
        let dir = std::env::temp_dir().join(format!("velt-startup-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let output = dir.join("app");
        let runtime = dir.join("libvelt_support.a");
        let req = |release| LinkRequest {
            target: "x86_64-unknown-linux-gnu",
            objects: &[],
            runtime_lib: &runtime,
            output: &output,
            release,
            native: &[],
            c_libs: &[],
            library: None,
        };
        assert!(file(&req(false), TargetOs::Linux).is_none());
        assert!(file(&req(true), TargetOs::MacOs).is_none());
        assert!(file(&req(true), TargetOs::Windows).is_none());
        let order = file(&req(true), TargetOs::Linux).unwrap();
        let path = dir.join(".app.startup-order");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), LINUX);
        let mut want = OsString::from("-Wl,--symbol-ordering-file=");
        want.push(&path);
        assert_eq!(
            order.lld_args(true),
            [want, "-Wl,--no-warn-symbol-ordering".into()]
        );
        drop(order);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
