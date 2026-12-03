//! Environment checks for `velt doctor`: version, runtime libraries (static, shared), std, linker
//! (bundled or system), installed target packs, WebAssembly linker, clang, the vpm home
//! directory and the selected toolchain version. Each returns a [`Check`] with a fix hint when something is missing.

use std::path::Path;

use super::{Check, Status};
use velt_loader as loader;

/// Label of the clang check (the smoke test runs a release build only when it passed).
pub const CLANG: &str = "clang";

/// All environment checks, in report order.
pub fn environment() -> Vec<Check> {
    let host = velt_codegen_cl::host_triple();
    vec![
        Check::ok("velt", crate::commands::version::version_line()),
        runtime_lib(&host),
        shared_runtime_lib(&host),
        std_lib(),
        linker(&host),
        targets(&host),
        wasm_linker(),
        clang(),
        zig(),
        lldb_script(),
        velt_home(),
        toolchain(),
    ]
}

/// Which toolchain version runs, and why, as the launcher told it (#948).
fn toolchain() -> Check {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    toolchain_from(
        var("VELT_LAUNCHER")
            .map(std::path::PathBuf::from)
            .as_deref(),
        var("VELT_TOOLCHAIN_SELECTED").map(|s| s.to_string_lossy().into_owned()),
    )
}

/// [`toolchain`] with `$VELT_LAUNCHER` and `$VELT_TOOLCHAIN_SELECTED`.
fn toolchain_from(launcher: Option<&Path>, selected: Option<String>) -> Check {
    const LABEL: &str = "toolchain";
    let Some(launcher) = launcher else {
        return Check::ok(LABEL, "started directly, not by the velt launcher");
    };
    let selected = selected.unwrap_or_else(|| "?".into());
    let default = match velt_toolchain::Root::of_launcher(launcher).map(|r| r.default()) {
        Some(Ok(Some(t))) => format!("default {t}"),
        Some(Ok(None)) => "no default".into(),
        Some(Err(e)) => e,
        None => "no toolchain root".into(),
    };
    Check::ok(
        LABEL,
        format!("{selected}; launcher {}, {default}", launcher.display()),
    )
}

/// The LLDB formatters are optional: without them the debugger shows Velt values as raw words.
fn lldb_script() -> Check {
    const LABEL: &str = "debugger scripts";
    match crate::debugger::lldb_script() {
        Some(path) => Check::ok(LABEL, path.display().to_string()),
        None => Check::bad(
            LABEL,
            Status::Warn,
            format!("{} not found", crate::debugger::LLDB_SCRIPT),
            format!(
                "an installed toolchain keeps it in <prefix>/share/velt/lldb/{}; reinstall, or \
                 set $VELT_SHARE to the directory holding `lldb/`",
                crate::debugger::LLDB_SCRIPT
            ),
        ),
    }
}

fn runtime_lib(host: &str) -> Check {
    match velt_link::find_runtime_lib(host) {
        Ok(path) => {
            let profile = match velt_link::runtime_lib_is_debug(&path) {
                Some(true) => " (debug build: `--release` programs run slowly with it)",
                Some(false) => " (release build)",
                None => "",
            };
            Check::ok("runtime lib", format!("{}{profile}", path.display()))
        }
        Err(msg) => Check::bad(
            "runtime lib",
            Status::Fail,
            msg,
            format!(
                "an installed toolchain keeps it in <prefix>/lib/{} next to <prefix>/bin/velt; \
                 reinstall, or set $VELT_RT_LIB",
                velt_link::runtime_lib_name(host)
            ),
        ),
    }
}

/// The shared runtime is optional: without it debug builds link the static one, only slower.
fn shared_runtime_lib(host: &str) -> Check {
    const LABEL: &str = "shared runtime";
    match velt_link::find_shared_runtime_lib(host) {
        Some(path) => Check::ok(LABEL, format!("{} (debug builds)", path.display())),
        None if std::env::var_os("VELT_RT_LINK").is_some_and(|v| v == "static")
            || std::env::var_os("VELT_RT_LIB").is_some_and(|v| !v.is_empty()) =>
        {
            Check::ok(LABEL, "not used ($VELT_RT_LINK=static or $VELT_RT_LIB is set)")
        }
        None => Check::bad(
            LABEL,
            Status::Warn,
            "not found: debug builds link the static runtime (slower)",
            format!(
                "an installed toolchain keeps it in <prefix>/lib/{} (`cargo build -p velt_rt_shared` \
                 in a checkout)",
                velt_link::shared_runtime_lib_name(
                    velt_link::TargetOs::from_triple(host).unwrap_or_else(velt_link::TargetOs::host)
                )
            ),
        ),
    }
}

fn std_lib() -> Check {
    let hint = "an installed toolchain keeps it in <prefix>/std next to <prefix>/bin; reinstall, \
                or set $VELT_STD to the std directory";
    match loader::std_root() {
        Some(root) if !root.is_dir() => Check::bad(
            "std",
            Status::Fail,
            format!("`{}` is not a directory", root.display()),
            hint,
        ),
        Some(root) => match loader::prelude_files(&root) {
            Ok(files) if files.is_empty() => Check::bad(
                "std",
                Status::Warn,
                format!("{} (no prelude/*.velt found)", root.display()),
                "the prelude (Array/Map methods, assert...) will be unavailable; reinstall the std sources",
            ),
            Ok(_) => Check::ok("std", root.display().to_string()),
            Err(e) => Check::bad("std", Status::Fail, e, "reinstall the std sources"),
        },
        None => Check::bad("std", Status::Fail, "standard library not found", hint),
    }
}

/// The bundled lld with its link kit when the toolchain has both, else the system linker (with
/// why the bundled one is not used).
fn linker(host: &str) -> Check {
    match velt_link::linker_report(host) {
        Ok(velt_link::LinkerReport::Bundled { lld, kit }) => Check::ok(
            "linker",
            format!("bundled {} (kit {})", lld.display(), kit.display()),
        ),
        Ok(velt_link::LinkerReport::System { program, why: None }) => {
            Check::ok("linker", format!("system {}", program.display()))
        }
        Ok(velt_link::LinkerReport::System {
            program,
            why: Some(why),
        }) => Check::ok(
            "linker",
            format!(
                "system {} (bundled linker not used: {})",
                program.display(),
                why.lines().next().unwrap_or_default()
            ),
        ),
        Err(msg) => Check::bad("linker", Status::Fail, "no usable linker", msg),
    }
}

/// The other targets `velt build --target` can build for (installed target packs).
fn targets(host: &str) -> Check {
    const LABEL: &str = "other targets";
    let installed: Vec<String> = velt_link::kit::targets_dir()
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .map(|entries| {
            let mut names: Vec<String> = entries
                .filter_map(Result::ok)
                .filter(|e| e.path().join(velt_link::kit::STAMP).is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                // `.<triple>.<pid>`: a `velt target add` in progress.
                .filter(|t| !t.starts_with('.') && !velt_link::same_target(t, host))
                .collect();
            names.sort();
            names
        })
        .unwrap_or_default();
    if installed.is_empty() {
        Check::ok(LABEL, "none (`velt target add <triple>` to cross-compile)")
    } else {
        Check::ok(LABEL, installed.join(", "))
    }
}

/// WebAssembly is optional: without a linker only `--target wasm32-*` builds fail.
fn wasm_linker() -> Check {
    const LABEL: &str = "wasm linker";
    match velt_link::find_linker("wasm32-wasip1") {
        Ok(path) => Check::ok(LABEL, path.display().to_string()),
        Err(msg) => Check::bad(
            LABEL,
            Status::Warn,
            format!("{msg} (optional: only `--target wasm32-*` builds need it)"),
            "install Rust (`rustup`): its rust-lld links WebAssembly",
        ),
    }
}

/// The pinned zig, whose clang release builds use without a system clang of its LLVM version.
/// Nothing is downloaded here; a failed download remembered by a build is taken back, so the next
/// release build tries again.
fn zig() -> Check {
    let home = vpm::locations::velt_home();
    let retried = home
        .as_deref()
        .ok()
        .and_then(velt_toolchain::zig::retry_download);
    let installed = home
        .as_deref()
        .ok()
        .and_then(velt_toolchain::zig::installed);
    zig_from(installed.as_deref(), retried)
}

/// [`zig`] with the zig installed, and the failed download taken back.
fn zig_from(installed: Option<&Path>, retried: Option<String>) -> Check {
    const LABEL: &str = "zig";
    let version = velt_toolchain::zig::VERSION;
    match (installed, retried) {
        (Some(zig), _) => Check::ok(LABEL, format!("{} ({version})", zig.display())),
        (None, None) => Check::ok(
            LABEL,
            format!("{version}, downloaded by the first release build (about 57 MB)"),
        ),
        (None, Some(why)) => Check::bad(
            LABEL,
            Status::Warn,
            format!(
                "the download of zig {version} failed ({why}); the next release build tries again"
            ),
            format!("check the network or proxy, or set $VELT_ZIG to a zig {version}"),
        ),
    }
}

fn clang() -> Check {
    clang_from(
        velt_codegen_llvm::describe_clang(),
        velt_codegen_llvm::no_clang_compiles(),
        velt_codegen_llvm::rejected_clang(),
    )
}

/// [`clang`] with the search's answers: which clang and why, whether it is one kept though none
/// compiles here (so a release build fails, with no fallback), and why none is in use.
fn clang_from(choice: Option<String>, none_compiles: bool, rejected: Option<String>) -> Check {
    let hint = if cfg!(windows) {
        "install LLVM (`winget install LLVM.LLVM`) or set $VELT_CLANG"
    } else if cfg!(target_os = "macos") {
        "install LLVM (`brew install llvm`) or set $VELT_CLANG"
    } else {
        // Distribution default `clang` packages may be too old (Ubuntu 22.04: 14).
        "install clang 16 or newer (e.g. `sudo apt install clang-18`) or set $VELT_CLANG"
    };
    match choice {
        Some(choice) if none_compiles => Check::bad(CLANG, Status::Warn, choice, hint),
        Some(choice) => Check::ok(CLANG, choice),
        None => Check::bad(
            CLANG,
            Status::Warn,
            format!(
                "{} (optional: `--release` falls back to the Cranelift backend)",
                rejected.unwrap_or_else(|| "not found".into())
            ),
            hint,
        ),
    }
}

fn velt_home() -> Check {
    let hint = "set $VELT_HOME (and/or $VELT_REGISTRY) to a writable directory";
    let loc = match vpm::Locations::from_env() {
        Ok(loc) => loc,
        Err(msg) => return Check::bad("velt home", Status::Fail, msg, hint),
    };
    // A remote registry (by default the public one) has no directory here to write.
    let local = loc.remote.is_none().then_some(&loc.registry);
    for dir in local.into_iter().chain([&loc.cache]) {
        if let Err(msg) = probe_writable(dir) {
            return Check::bad("velt home", Status::Fail, msg, hint);
        }
    }
    let found = format!("registry {}, cache {}", loc.describe(), loc.cache.display());
    match loc.unused_local_registry() {
        Some(warning) => Check::bad("velt home", Status::Warn, found, warning),
        None => Check::ok("velt home", found),
    }
}

/// Create `dir` if needed, then write and delete a probe file in it.
fn probe_writable(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create `{}`: {e}", dir.display()))?;
    let probe = dir.join(format!(".velt-doctor-{}", std::process::id()));
    std::fs::write(&probe, b"ok")
        .map_err(|e| format!("`{}` is not writable: {e}", dir.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The zig line: installed, to come with the first release build, or a failed download the
    /// next release build tries again.
    #[test]
    fn zig_says_whether_a_release_build_downloads_it() {
        let check = zig_from(Some(Path::new("/h/cache/zig/0.17.1/zig")), None);
        assert_eq!(check.status, Status::Ok);
        assert!(
            check.detail.starts_with("/h/cache/zig/0.17.1/zig ("),
            "{}",
            check.detail
        );
        let check = zig_from(None, None);
        assert_eq!(check.status, Status::Ok);
        assert!(
            check
                .detail
                .contains("downloaded by the first release build"),
            "{}",
            check.detail
        );
        let check = zig_from(None, Some("timed out 2 min ago".into()));
        assert_eq!(check.status, Status::Warn);
        assert!(
            check.detail.contains("timed out 2 min ago") && check.detail.contains("tries again")
        );
        assert!(check.hint.unwrap().contains("$VELT_ZIG"));
    }

    /// A clang kept though none compiles here isn't a pass: the release smoke test would fail.
    #[test]
    fn no_clang_that_compiles_is_a_warning() {
        let text = "x/clang (clang 29.0.0): no clang found compiles for this machine";
        let check = clang_from(Some(text.into()), true, None);
        assert_eq!(check.status, Status::Warn);
        assert_eq!(check.detail, text);
        assert!(check.hint.unwrap().contains("$VELT_CLANG"));
        let check = clang_from(Some("x/clang (clang 29.0.0)".into()), false, None);
        assert_eq!(check.status, Status::Ok);
        let check = clang_from(None, false, Some("too old".into()));
        assert_eq!(check.status, Status::Warn);
        assert!(check.detail.starts_with("too old"), "{}", check.detail);
    }

    #[test]
    fn the_toolchain_line_says_what_the_launcher_selected() {
        let direct = toolchain_from(None, None);
        assert!(
            direct.detail.contains("started directly"),
            "{}",
            direct.detail
        );
        let tmp = tempfile::tempdir().unwrap();
        let launcher = tmp.path().join("bin").join("velt");
        let selected = "0.1.2 (velt: \"0.1\" in /p/package.velt:3)".to_string();
        let check = toolchain_from(Some(&launcher), Some(selected.clone()));
        assert!(check.detail.starts_with(&selected), "{}", check.detail);
        assert!(check.detail.ends_with("no default"), "{}", check.detail);
        std::fs::write(tmp.path().join("default"), "0.1.2\n").unwrap();
        let check = toolchain_from(Some(&launcher), Some(selected));
        assert!(check.detail.ends_with("default 0.1.2"), "{}", check.detail);
    }

    #[test]
    fn writable_probe() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("a/b");
        probe_writable(&dir).unwrap();
        assert!(dir.is_dir());
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            0,
            "probe file left behind"
        );
    }
}
