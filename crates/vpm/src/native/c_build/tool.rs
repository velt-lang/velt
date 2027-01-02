//! Running the compiler of a package's C sources: zig, or the system's own (`system_cc.rs`), with
//! nothing of this machine's environment that would change what it makes.

use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::ndk::Ndk;

use super::{runs, system_cc::SystemCc, Stop};

pub(crate) struct Tool<'a> {
    pub(super) zig: &'a Path,
    pub(super) cache: &'a Path,
    pub(super) target: &'a str,
    /// What compiles and links C in zig's place.
    pub(super) system: Option<&'a SystemCc>,
    /// velt.h's directory, searched for `<velt.h>` ([`super::CBuildRequest::velt_h`]).
    pub(super) velt_h: Option<&'a Path>,
    pub(super) stop: &'a Stop,
}

impl Tool<'_> {
    /// zig itself, absolute: what runs it has other directories.
    pub(crate) fn zig_path(&self) -> PathBuf {
        crate::relpath::plain(&crate::relpath::absolute(self.zig))
    }

    /// The directory with the compiler's own headers.
    pub(super) fn headers(&self) -> PathBuf {
        match self.system {
            Some(cc) => cc.headers().to_path_buf(),
            None => {
                let zig = self.zig_path();
                let zig = zig.canonicalize().unwrap_or(zig);
                zig.parent().map_or(zig.clone(), Path::to_path_buf)
            }
        }
    }

    /// The target as zig names it.
    pub(crate) fn target_name(&self) -> &str {
        self.target
    }

    /// The NDK, for Android.
    pub(crate) fn ndk(&self) -> Option<&Ndk> {
        match self.system {
            Some(SystemCc::Ndk(ndk)) => Some(ndk),
            _ => None,
        }
    }

    /// Whether Xcode compiles and links in zig's place: for iOS.
    pub(crate) fn is_xcode(&self) -> bool {
        matches!(self.system, Some(SystemCc::Xcode(_)))
    }

    /// The variables that keep zig's caches in one place.
    pub(crate) fn caches(&self) -> [(&'static str, PathBuf); 2] {
        let cache = crate::relpath::plain(&crate::relpath::absolute(self.cache));
        ["ZIG_GLOBAL_CACHE_DIR", "ZIG_LOCAL_CACHE_DIR"].map(|name| (name, cache.clone()))
    }

    /// `zig <args>` in `dir`, with zig's caches in one place and the clock fixed (C's `__DATE__`
    /// and `__TIME__`, a DLL's timestamp). `Err` holds what it printed.
    pub(crate) fn run(&self, dir: &Path, args: &[String]) -> Result<(), String> {
        self.output(dir, args).map(drop)
    }

    /// What [`Tool::run`] prints on stderr when it succeeds.
    pub(crate) fn output(&self, dir: &Path, args: &[String]) -> Result<String, String> {
        // No verbatim directory (`\\?\E:\pkg`, a canonical path on Windows): a relative path
        // under it, `-I.`'s `./native/x.h` too, would keep its `/`, which a verbatim path doesn't
        // read as a separator.
        let system = self
            .system
            .filter(|_| args.first().is_some_and(|a| a == "cc"));
        let mut command = match system {
            Some(cc) => cc.cc(&args[1..]),
            None => {
                let mut zig = Command::new(self.zig);
                zig.args(args);
                zig
            }
        };
        command.current_dir(crate::relpath::plain(dir));
        for (name, _) in std::env::vars_os().filter(|(name, _)| steers(name)) {
            command.env_remove(name);
        }
        command.envs(self.caches()).env("SOURCE_DATE_EPOCH", "0");
        let (done, stderr) = runs::run(&mut command, self.stop)
            .map_err(|e| format!("cannot run `{}`: {e}", command.get_program().display()))?;
        if done {
            return Ok(stderr);
        }
        Err(format!(
            "`{} {}` failed:\n{}",
            system.map_or("zig", SystemCc::name),
            args.first().map(String::as_str).unwrap_or(""),
            stderr.trim()
        ))
    }
}

/// Does the variable `name` change what zig, clang or lld make of the same arguments? They add this
/// machine's directories to every include (`CPATH`), options to every compile (`CCC_OVERRIDE_OPTIONS`),
/// another C library (`ZIG_LIBC`). None is in a bundle's key, so none reaches them. (`ZIG_LIB_DIR` says where
/// zig is installed: [`kept`].)
pub(super) fn steers(name: &std::ffi::OsStr) -> bool {
    const NAMES: [&str; 17] = [
        "CPATH",
        "C_INCLUDE_PATH",
        "CPLUS_INCLUDE_PATH",
        "OBJC_INCLUDE_PATH",
        "OBJCPLUS_INCLUDE_PATH",
        "LIBRARY_PATH",
        "COMPILER_PATH",
        "GCC_EXEC_PREFIX",
        "SDKROOT",
        "MACOSX_DEPLOYMENT_TARGET",
        "DEPENDENCIES_OUTPUT",
        "SUNPRO_DEPENDENCIES",
        "INCLUDE",
        "LIB",
        "LIBPATH",
        "CL",
        "_CL_",
    ];
    let name = name.to_string_lossy().to_uppercase();
    let starts = |with: &str| name.starts_with(with);
    NAMES.contains(&name.as_str())
        || ["CCC_", "CLANG_", "RC_DEBUG_", "LLD_"]
            .into_iter()
            .any(starts)
        || starts("ZIG_") && name != ZIG_LIB_DIR
}

pub(super) const ZIG_LIB_DIR: &str = "ZIG_LIB_DIR";
