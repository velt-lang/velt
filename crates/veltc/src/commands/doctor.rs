//! What `velt doctor` asks the compiler: whether its own parts are usable on this machine (the
//! runtime library, std, the linkers, target packs, clang, zig, the debugger scripts). Each check
//! says how to fix what is not. `velt` prints them with its own checks and the smoke test.

use std::path::Path;

use serde_json::{json, Value};
use velt_loader as loader;

/// How one check came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    /// Works.
    Ok,
    /// Optional feature unavailable; does not fail `doctor`.
    Warn,
    /// Required and broken: `doctor` exits 1.
    Fail,
}

/// One line of the report.
#[derive(Debug)]
struct Check {
    /// Short label (`runtime lib`, `linker`...).
    name: &'static str,
    /// Outcome.
    status: Status,
    /// What was found (path, version) or what went wrong.
    detail: String,
    /// How to fix a warning or failure.
    hint: Option<String>,
}

impl Check {
    fn ok(name: &'static str, detail: impl Into<String>) -> Check {
        Check {
            name,
            status: Status::Ok,
            detail: detail.into(),
            hint: None,
        }
    }

    fn bad(
        name: &'static str,
        status: Status,
        detail: impl Into<String>,
        hint: impl Into<String>,
    ) -> Check {
        Check {
            name,
            status,
            detail: detail.into(),
            hint: Some(hint.into()),
        }
    }

    fn to_json(&self) -> Value {
        let status = match self.status {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Fail => "fail",
        };
        json!({ "name": self.name, "status": status, "detail": self.detail, "hint": self.hint })
    }
}

/// Label of the clang check.
const CLANG: &str = "clang";

/// The checks in report order, the version, and whether a release build finds a clang now.
pub fn report() -> Value {
    velt_codegen_llvm::ask_every_clang();
    let host = velt_codegen_cl::host_triple();
    let checks = [
        runtime_lib(&host),
        std_lib(),
        linker(&host),
        targets(&host),
        wasm_linker(),
        clang(),
        zig(),
        lldb_script(),
    ];
    // zig's clang, when the first release build hasn't downloaded it yet, is described but not
    // here.
    let clang = velt_codegen_llvm::available()
        && (checks.iter()).any(|c| c.name == CLANG && c.status == Status::Ok);
    json!({
        "version": super::version::version_line(),
        "clang": clang,
        "checks": checks.iter().map(Check::to_json).collect::<Vec<_>>(),
    })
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
        Ok(path) => Check::ok("runtime lib", path.display().to_string()),
        Err(msg) => Check::bad(
            "runtime lib",
            Status::Fail,
            msg,
            format!(
                "an installed toolchain keeps it in <prefix>/lib/{} next to <prefix>/bin/velt; \
                 reinstall, or set $VELT_SUPPORT_LIB",
                velt_link::runtime_lib_name(host)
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
/// Nothing is downloaded here.
fn zig() -> Check {
    let home = vpm::locations::velt_home().ok();
    zig_from(
        home.as_deref()
            .and_then(velt_toolchain::zig::installed)
            .as_deref(),
    )
}

/// [`zig`] with the zig installed.
fn zig_from(installed: Option<&Path>) -> Check {
    let version = velt_toolchain::zig::VERSION;
    let detail = match installed {
        Some(zig) => format!("{} ({version})", zig.display()),
        None => format!("{version}, downloaded by the first release build (about 57 MB)"),
    };
    Check::ok("zig", detail)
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn checks_as_json() {
        let found = zig_from(Some(Path::new("/h/zig"))).to_json();
        let version = velt_toolchain::zig::VERSION;
        assert_eq!(
            found,
            json!({ "name": "zig", "status": "ok", "detail": format!("/h/zig ({version})"), "hint": null })
        );
        let later = zig_from(None);
        assert_eq!(later.status, Status::Ok);
        assert!(
            later.detail.contains("the first release build"),
            "{later:?}"
        );
        let broken = Check::bad("std", Status::Fail, "not found", "reinstall").to_json();
        assert_eq!(
            (&broken["status"], &broken["hint"]),
            (&json!("fail"), &json!("reinstall"))
        );
    }
}
