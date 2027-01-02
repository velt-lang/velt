//! Native linking: object files + velt_support's archive → executable, per platform.
//! The public API below is a contract (maintainer-owned).
//!
//! - The bundled linker ([`bundled`]): the toolchain's own `lld` plus a link kit for the target
//!   ([`kit`]: import libraries or stub libraries and startup objects), so no system linker,
//!   SDK or C compiler is needed. Used whenever the toolchain has both.
//! - Otherwise the system linker:
//!   - Windows (MSVC): `link.exe` is located with `cc::windows_registry::find_tool`, which reads
//!     the registry / vswhere and returns the `LIB`/`PATH` environment for the MSVC + Windows
//!     SDK libraries, so no "Developer Command Prompt" is needed. With `lld-link.exe` on `PATH`
//!     the link runs that, in the same environment ([`fast_ld`]).
//!   - Linux / macOS: the system C compiler driver (`cc`) is used as the linker, on macOS only
//!     to say once what `ld` command it runs, which later links run themselves ([`macos_ld`]);
//!     on Linux with
//!     `-fuse-ld=mold`/`lld` when those are installed, lld under a versioned name
//!     (`ld.lld-18`) too ([`fast_ld`]).
//!
//! - C libraries packages build from `sources` ([`NativeLink`], docs/internals/design/c-ffi.md
//!   "Where libraries come from"): a static library linked like the program's own objects, or a
//!   shared library (`-l` + rpath on Unix; the import library plus a copy of the DLL beside the
//!   executable on Windows).
//!
//! `$VELT_LINKER` chooses ([`bundled`]): `bundled` or `system` forces that linker; any other
//! value overrides the system linker program (the argument style stays the same).
//! Cross-linking (target OS != host OS) needs the bundled linker and a kit for the target, except
//! for the WebAssembly targets (`wasm`: `wasm-ld`, the same on every host).

use std::path::{Path, PathBuf};
use std::process::Command;

use velt_common::target::System;

mod archive;
pub mod bundled;
mod coff_run;
mod fast_ld;
mod hook_library;
mod host;
mod host_libs;
mod ios;
pub mod kit;
mod library;
mod lld;
mod macos_ld;
mod macos_sdk;
mod native;
mod shared;
mod startup_order;
mod system;
pub mod wasm;

pub use archive::{archive_index, write_archive};
pub use hook_library::{hook_library_extension, link_hook_library, HostExports};
pub use host::{host_triple, same_target};
pub use native::NativeLink;
pub(crate) use system::{
    find_system_linker, msvc_args, msvc_linker, platform, unix_args, unix_linker,
};

/// Everything needed to link one executable.
pub struct LinkRequest<'a> {
    /// Target triple.
    pub target: &'a str,
    /// Object files to link.
    pub objects: &'a [PathBuf],
    /// Path to velt_support's archive (`velt_support.lib` / `libvelt_support.a`). The linker searches
    /// it last, for what the objects call and no C library defines: mimalloc's functions, which
    /// std's heap hooks call, and compiler helpers (LLVM's `__aarch64_*` on arm64 Linux). Before
    /// the C libraries it would serve what they define too (a program's `fmod`).
    pub runtime_lib: &'a Path,
    /// Executable to produce.
    pub output: &'a Path,
    /// Link with release settings (strip debug info, etc.).
    pub release: bool,
    /// Native libraries of packages (empty for most programs).
    pub native: &'a [NativeLink],
    /// The C libraries of packages' `declare c` functions, as linker arguments (`-lsqlite3`,
    /// `-framework Accelerate`, `sqlite3.lib`): linked into every build of the program.
    pub c_libs: &'a [String],
    /// Make a shared library that exports these functions and nothing else, not an executable.
    pub library: Option<&'a [String]>,
}

/// Operating-system family a target triple links for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOs {
    /// MSVC toolchain (`link.exe`).
    Windows,
    /// Apple `cc`/`ld64`.
    MacOs,
    /// Xcode's clang ([`ios`]).
    Ios,
    /// GNU/Linux `cc`.
    Linux,
}

impl TargetOs {
    /// Classify a target triple (`x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, ...); `None`
    /// for a system without a link of its own here, which is not linked as a relative of it.
    pub fn from_triple(target: &str) -> Option<TargetOs> {
        match System::of(target)? {
            System::Windows => Some(TargetOs::Windows),
            System::MacOs => Some(TargetOs::MacOs),
            // The objects and the linker are Linux's; the kit says what differs (`kit::KitKind`).
            System::Linux | System::Android => Some(TargetOs::Linux),
            System::Ios { .. } => Some(TargetOs::Ios),
            System::Wasi | System::Web => None,
        }
    }

    /// The OS this compiler runs on.
    pub fn host() -> TargetOs {
        match std::env::consts::OS {
            "windows" => TargetOs::Windows,
            "macos" => TargetOs::MacOs,
            _ => TargetOs::Linux,
        }
    }
}

/// File name of the runtime static library for `target`.
pub fn runtime_lib_name(target: &str) -> &'static str {
    if wasm::WasmFlavor::from_triple(target).is_some() {
        return wasm::RUNTIME_LIB_NAME;
    }
    let os = TargetOs::from_triple(target).unwrap_or_else(TargetOs::host);
    platform(os).runtime_lib_name
}

/// Why no program for `target` can be linked on this machine, whatever is installed: one for iOS off
/// a Mac. Asked before a build, which would compile the whole program first.
pub fn refuse_link_here(target: &str) -> Result<(), String> {
    match TargetOs::from_triple(target) {
        Some(TargetOs::Ios) => ios::refusal(target, TargetOs::host()).map_or(Ok(()), Err),
        _ => Ok(()),
    }
}

/// CONTRACT: produce an executable. Error string should include the linker's stderr.
pub fn link(req: &LinkRequest) -> Result<(), String> {
    if let Some(flavor) = wasm::WasmFlavor::from_triple(req.target) {
        return wasm::link(req, flavor);
    }
    let os = TargetOs::from_triple(req.target)
        .ok_or_else(|| format!("unsupported target `{}`", req.target))?;
    let choice = bundled::choose(bundled::Request::from_env(), || bundled::find(req.target))?;
    refuse_link_here(req.target)?;
    // Android is a Linux to `TargetOs`, and this machine's `cc` would take its own C library for it.
    let other = os != TargetOs::host() || System::of(req.target) == Some(System::Android);
    if os != TargetOs::Ios && other && !matches!(choice, bundled::Choice::Bundled(_)) {
        return Err(format!(
            "cross-OS linking needs the bundled linker and a link kit for `{}`, and this toolchain \
             has none ({})",
            req.target,
            match &choice {
                bundled::Choice::System { why: Some(why) } => why.as_str(),
                _ => "$VELT_LINKER selects another linker",
            }
        ));
    }
    if !req.runtime_lib.is_file() {
        return Err(format!(
            "runtime library not found: {}",
            req.runtime_lib.display()
        ));
    }
    if let Some(dir) = req.output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    native::check_files(req.native)?;
    let why_not_bundled = match &choice {
        bundled::Choice::System { why } => why.clone(),
        _ => None,
    };
    library::check(req, os)?;
    let linked = match choice {
        bundled::Choice::Bundled(b) => link_with_bundled(req, &b, os),
        _ => link_with_system(req, os)
            .map_err(|e| with_bundled_reason(e, why_not_bundled.as_deref())),
    };
    library::done(req);
    linked
}

/// The system linker's link (`link.exe`, `cc`).
fn link_with_system(req: &LinkRequest, os: TargetOs) -> Result<(), String> {
    match os {
        TargetOs::Windows => {
            let cmd = msvc_linker(req.target)?;
            let args = msvc_args(req)?;
            // lld-link when it is installed, with what `link.exe` was found with; `link.exe`
            // when there is none or its link fails (`fast_ld`).
            let fast = fast_ld::applies_on_windows(os, linker_override().is_some())
                .then(|| fast_ld::lld_link(&cmd))
                .flatten();
            let linked = match fast {
                Some(lld) => coff_run::run_coff_linker(lld, args.clone(), req.output).is_ok(),
                None => false,
            };
            if !linked {
                coff_run::run_coff_linker(cmd, args, req.output)?;
            }
            native::place_dlls(req.native, req.output)
        }
        TargetOs::Ios => {
            let mut cmd = ios::linker(req.target);
            cmd.args(unix_args(req, os)?);
            run_linker(cmd)
        }
        TargetOs::Linux | TargetOs::MacOs => {
            let args = unix_args(req, os)?;
            let fast = fast_ld::applies(os, linker_override().is_some())
                .then(fast_ld::fast)
                .flatten();
            // Kept to the end of the link: it may hold a directory the link reads.
            if let Some(fast) = &fast {
                let mut cmd = unix_linker();
                cmd.args(&fast.args).args(&args);
                cmd.args(fast_ld::fold_equal(req.release));
                // Kept to the end of the link, as `fast`.
                let order = startup_order::file(req, os).filter(|_| fast.lld);
                if let Some(order) = &order {
                    cmd.args(order.lld_args(true));
                }
                if run_linker(cmd).is_ok() {
                    return Ok(());
                }
            }
            // macOS: `ld` itself, with the arguments the driver would give it, where those are
            // known (`macos_ld`); through the driver otherwise, and when that link fails.
            if macos_ld::applies(os, linker_override().is_some()) {
                if let Some(macos_ld::Direct { command, kept }) = macos_ld::direct(&args) {
                    if run_linker(command).is_ok() {
                        return Ok(());
                    }
                    kept.forget();
                }
            }
            let mut cmd = unix_linker();
            cmd.args(&args);
            run_linker(cmd)
        }
    }
}

/// The main thread's stack on Windows: 8 MiB, as on Linux and macOS (and the WebAssembly
/// stack, `wasm.rs`), instead of the 1 MiB `link.exe` reserves by default, so that a program
/// recurses as deep on every platform.
const WINDOWS_STACK: &str = "/STACK:8388608";

/// The program names its PDB without the directory it was built in: a debugger looks beside the
/// program for it.
const WINDOWS_PDB_NAME: &str = "/PDBALTPATH:%_PDB%";

/// How the error starts when the linker program cannot be started (see [`with_bundled_reason`]).
const LINKER_NOT_RUN: &str = "failed to run linker";

/// A system link that failed because there is no system linker (`link.exe` not found, `cc`
/// not runnable), after the bundled linker was passed over for `why`: say why, since a toolchain
/// with a bundled linker should not need one. Other link errors are left as they are.
fn with_bundled_reason(err: String, why: Option<&str>) -> String {
    let no_linker = err.starts_with(system::NO_MSVC_LINKER) || err.starts_with(LINKER_NOT_RUN);
    match why {
        Some(why) if no_linker => format!("{err}\n(the bundled linker cannot be used: {why})"),
        _ => err,
    }
}

/// Link with the bundled lld and kit `b` regardless of `$VELT_LINKER` (what [`link`] does when it
/// chooses the bundled linker; tests use it with a kit of their own).
pub fn link_bundled(req: &LinkRequest, b: &bundled::Bundled) -> Result<(), String> {
    let os = TargetOs::from_triple(req.target)
        .ok_or_else(|| format!("unsupported target `{}`", req.target))?;
    if !req.runtime_lib.is_file() {
        return Err(format!(
            "runtime library not found: {}",
            req.runtime_lib.display()
        ));
    }
    if let Some(dir) = req.output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    native::check_files(req.native)?;
    link_with_bundled(req, b, os)
}

/// Link `req`'s objects into a shared library for Android, which an app loads, with the version
/// script `exports`: the names it lists as global are the only ones the file exports.
pub fn link_bionic_library(
    req: &LinkRequest,
    b: &bundled::Bundled,
    exports: &Path,
) -> Result<(), String> {
    if b.kit.kind != kit::KitKind::Android {
        return Err(format!("`{}` is not an Android target", req.target));
    }
    native::check_files(req.native)?;
    let mut cmd = b.command(lld::flavor(b.kit.kind));
    cmd.args(lld::elf_bionic_library_args(req, &b.kit, exports));
    run_linker(cmd)
}

fn link_with_bundled(req: &LinkRequest, b: &bundled::Bundled, os: TargetOs) -> Result<(), String> {
    let mut cmd = b.command(lld::flavor(b.kit.kind));
    let args = lld::args(req, &b.kit)?;
    if os == TargetOs::Windows {
        coff_run::run_coff_linker(cmd, args, req.output)?;
    } else {
        cmd.args(args);
        // Kept to the end of the link, as `order`.
        let host = match os {
            TargetOs::MacOs => host_libs::macos_libs(req, &b.kit)?,
            _ => None,
        };
        if let Some(host) = &host {
            cmd.args(&host.search);
            cmd.args(host.roots.iter().flat_map(|r| r.args()));
        }
        let order = startup_order::file(req, os);
        if let Some(order) = &order {
            cmd.args(order.lld_args(false));
        }
        run_linker(cmd)?;
    }
    if os == TargetOs::Windows {
        native::place_dlls(req.native, req.output)?;
    }
    Ok(())
}

/// Which linker [`link`] uses for a target, and why (for `velt doctor`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkerReport {
    /// The bundled lld with the kit in `kit`.
    Bundled { lld: PathBuf, kit: PathBuf },
    /// The system linker `program`; `why` says why the bundled one is not used (`None` when
    /// `$VELT_LINKER` asks for the system linker or names a program).
    System {
        program: PathBuf,
        why: Option<String>,
    },
}

/// Which linker [`link`] would use for `target` (see [`LinkerReport`]), or why none is usable.
pub fn linker_report(target: &str) -> Result<LinkerReport, String> {
    if wasm::WasmFlavor::from_triple(target).is_some() {
        return find_linker(target).map(|program| LinkerReport::System { program, why: None });
    }
    match bundled::choose(bundled::Request::from_env(), || bundled::find(target))? {
        bundled::Choice::Bundled(b) => Ok(LinkerReport::Bundled {
            lld: b.lld,
            kit: b.kit.dir,
        }),
        bundled::Choice::Override | bundled::Choice::System { why: None } => {
            find_system_linker(target).map(|program| LinkerReport::System { program, why: None })
        }
        bundled::Choice::System { why: Some(why) } => find_system_linker(target)
            .map(|program| LinkerReport::System {
                program,
                why: Some(why.clone()),
            })
            .map_err(|e| format!("{e}\n(the bundled linker cannot be used: {why})")),
    }
}

/// What identifies the linker [`link`] would use for `target`, for build stamps: a link with
/// another linker (or another kit) must not be skipped as up to date.
pub fn linker_identity(target: &str) -> String {
    let request = bundled::Request::from_env();
    let choice = bundled::choose(request.clone(), || bundled::find(target));
    match choice {
        Ok(bundled::Choice::Bundled(b)) => bundled::identity(&b),
        _ => format!("{request:?}"),
    }
}

/// The linker program [`link`] would run for `target` (the bundled lld, or the system linker;
/// [`linker_report`] says which and why), or why none is usable. `$VELT_LINKER` is reported
/// as-is; the default unix `cc` must answer `--version`.
pub fn find_linker(target: &str) -> Result<PathBuf, String> {
    if wasm::WasmFlavor::from_triple(target).is_some() {
        return wasm::find_wasm_ld().map(|(cmd, _)| PathBuf::from(cmd.get_program()));
    }
    match linker_report(target)? {
        LinkerReport::Bundled { lld, .. } => Ok(lld),
        LinkerReport::System { program, .. } => Ok(program),
    }
}

/// `$VELT_LINKER` when it names a linker program (not the `bundled` / `system` keywords).
pub(crate) fn linker_override() -> Option<Command> {
    match bundled::Request::from_env() {
        bundled::Request::Program(p) => Some(Command::new(p)),
        _ => None,
    }
}

pub(crate) fn run_linker(mut cmd: Command) -> Result<(), String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let out = cmd
        .output()
        .map_err(|e| format!("{LINKER_NOT_RUN} `{program}`: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let code = out
        .status
        .code()
        .map_or_else(|| "signal".to_string(), |c| c.to_string());
    let mut msg = format!("linker `{program}` failed (exit code {code})");
    for stream in [&out.stdout, &out.stderr] {
        let text = String::from_utf8_lossy(stream);
        let text = text.trim();
        if !text.is_empty() {
            msg.push('\n');
            msg.push_str(text);
        }
    }
    Err(msg)
}

/// CONTRACT: locate the runtime library. Order: `$VELT_SUPPORT_LIB`, then next to the current
/// executable (cargo puts `velt_support.lib`/`libvelt_support.a` in `target/<profile>/`), then the
/// installed layout (`<prefix>/bin/velt` + `<prefix>/lib/<runtime lib>`).
pub fn find_runtime_lib(target: &str) -> Result<PathBuf, String> {
    let env = std::env::var_os("VELT_SUPPORT_LIB").filter(|s| !s.is_empty());
    let exe = std::env::current_exe().ok();
    find_runtime_lib_in(target, env.map(PathBuf::from), exe.as_deref())
}

/// Testable core of [`find_runtime_lib`]: `env` is `$VELT_SUPPORT_LIB`, `exe` the current executable.
/// Searches the exe's directory, then its parent (cargo test binaries live in `target/<profile>/deps/`),
/// then `<exe dir>/../lib` (installed toolchain).
pub fn find_runtime_lib_in(
    target: &str,
    env: Option<PathBuf>,
    exe: Option<&Path>,
) -> Result<PathBuf, String> {
    find_runtime_lib_for(target, &host_triple(), env, exe)
}

/// [`find_runtime_lib_in`] on a host `host`: the toolchain's own runtime (`lib/`, a checkout's
/// `target/<profile>/`) serves only the host target; another target's is in
/// `lib/targets/<triple>/` (its target pack).
fn find_runtime_lib_for(
    target: &str,
    host: &str,
    env: Option<PathBuf>,
    exe: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(p) = env {
        return if p.is_file() {
            Ok(p)
        } else {
            Err(format!(
                "$VELT_SUPPORT_LIB points to `{}`, which does not exist",
                p.display()
            ))
        };
    }
    let name = runtime_lib_name(target);
    let mut searched = vec![];
    let flavor = wasm::WasmFlavor::from_triple(target);
    if let (Some(dir), Some(flavor)) = (exe.and_then(Path::parent), flavor) {
        for cand in wasm::runtime_lib_candidates(dir, flavor) {
            if cand.is_file() {
                return Ok(cand);
            }
            searched.push(cand);
        }
    } else {
        let is_host = same_target(target, host);
        for cand in native_runtime_candidates(native_search_dirs(exe), target, name, is_host) {
            if cand.is_file() {
                return Ok(cand);
            }
            searched.push(cand);
        }
    }
    let list: Vec<String> = searched
        .iter()
        .map(|p| format!("  {}", p.display()))
        .collect();
    // A non-host target's runtime comes with its target pack (`lib/targets/<triple>/`), and so
    // does WASI's (`wasm::runtime_lib_candidates`).
    let wasi = flavor == Some(wasm::WasmFlavor::Wasi);
    if wasi || (flavor.is_none() && !same_target(target, host)) {
        let checkout = if wasi {
            format!("`cargo build -p velt_support --target {target}`")
        } else {
            format!(
                "`cargo build -p velt_support --target {target}`, then `velt-kit build --target \
                 {target} --runtime <it> --out <prefix>/lib/targets/{target}`"
            )
        };
        return Err(format!(
            "this toolchain has no runtime for `{target}`; searched:\n{}\ninstall the target with \
             `velt target add {target}` (from a source checkout: {checkout})",
            list.join("\n")
        ));
    }
    let build = match flavor {
        Some(f) => format!("cargo build -p velt_support --target {}", f.rust_triple()),
        None => "cargo build -p velt_support".into(),
    };
    Err(format!(
        "could not find the Velt runtime library `{name}`; searched:\n{}\nbuild it with `{build}` or set $VELT_SUPPORT_LIB",
        list.join("\n")
    ))
}

/// Runtime library candidates for a native target in the search directories `dirs`: first the
/// target's own directory (`<dir>/targets/<triple>/`, where a toolchain keeps the runtime of a
/// target other than the host beside its link kit), then, for the host target only, the
/// directories themselves (the host's runtime: another target's has the same file name).
fn native_runtime_candidates(
    dirs: Vec<PathBuf>,
    target: &str,
    name: &str,
    is_host: bool,
) -> Vec<PathBuf> {
    let own = kit::kit_dirs(&dirs, target)
        .into_iter()
        .map(|d| d.join(name));
    if !is_host {
        return own.collect();
    }
    own.chain(dirs.iter().map(|d| d.join(name))).collect()
}

/// Where the native runtime libraries are looked for, given the current executable: its
/// directory, then its parent (cargo test binaries live in `target/<profile>/deps/`), then
/// `<exe dir>/../lib` (installed toolchain).
pub(crate) fn native_search_dirs(exe: Option<&Path>) -> Vec<PathBuf> {
    let Some(dir) = exe.and_then(Path::parent) else {
        return vec![];
    };
    let mut dirs = vec![dir.to_path_buf()];
    if let Some(parent) = dir.parent() {
        dirs.push(parent.to_path_buf());
        dirs.push(parent.join("lib"));
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_triples() {
        assert_eq!(
            TargetOs::from_triple("x86_64-pc-windows-msvc"),
            Some(TargetOs::Windows)
        );
        assert_eq!(
            TargetOs::from_triple("aarch64-apple-darwin"),
            Some(TargetOs::MacOs)
        );
        assert_eq!(
            TargetOs::from_triple("x86_64-unknown-linux-gnu"),
            Some(TargetOs::Linux)
        );
        assert_eq!(
            TargetOs::from_triple("aarch64-linux-android"),
            Some(TargetOs::Linux)
        );
        for none in [
            "wasm32-unknown-unknown",
            "aarch64-apple-tvos",
            "x86_64-unknown-linux-ohos",
        ] {
            assert_eq!(TargetOs::from_triple(none), None, "{none}");
        }
        assert_eq!(
            runtime_lib_name("x86_64-pc-windows-msvc"),
            "velt_support.lib"
        );
        assert_eq!(
            runtime_lib_name("aarch64-unknown-linux-gnu"),
            "libvelt_support.a"
        );
        assert!(find_linker("riscv64-unknown-none")
            .unwrap_err()
            .contains("unsupported target"));
        assert_eq!(runtime_lib_name("wasm32-wasip1"), "libvelt_support.a");
    }

    #[test]
    fn ios_is_linked_as_itself() {
        let target = "aarch64-apple-ios-sim";
        assert_eq!(TargetOs::from_triple(target), Some(TargetOs::Ios));
        assert_eq!(runtime_lib_name(target), "libvelt_support.a");
        let objects = [PathBuf::from("p.o")];
        let libs = ["-framework", "UIKit", "-lSystem"].map(String::from);
        let args = unix_args(
            &LinkRequest {
                target,
                objects: &objects,
                runtime_lib: Path::new("libvelt_support.a"),
                output: Path::new("out"),
                release: false,
                native: &[],
                c_libs: &libs,
                library: None,
            },
            TargetOs::Ios,
        )
        .unwrap();
        let args: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        assert!(args[1].starts_with("arm64-apple-ios") && args[1].ends_with("-simulator"));
        assert!(!args.iter().any(|a| a.contains("macosx")), "{args:?}");
        let end = ["-framework", "UIKit", "libvelt_support.a", "-o", "out"];
        assert_eq!(args[args.len() - end.len()..], end);
    }

    #[test]
    fn rejects_cross_linking() {
        let other = match TargetOs::host() {
            TargetOs::Windows => "x86_64-unknown-linux-gnu",
            _ => "x86_64-pc-windows-msvc",
        };
        let err = link(&LinkRequest {
            target: other,
            objects: &[],
            runtime_lib: Path::new("x"),
            output: Path::new("y"),
            release: false,
            native: &[],
            c_libs: &[],
            library: None,
        })
        .unwrap_err();
        assert!(err.contains("cross-OS linking"), "{err}");
    }

    #[test]
    fn runtime_lookup_order() {
        let tmp = std::env::temp_dir().join(format!("velt_link_lookup_{}", std::process::id()));
        let deps = tmp.join("debug").join("deps");
        std::fs::create_dir_all(&deps).unwrap();
        let target = "x86_64-unknown-linux-gnu";
        let exe = deps.join("test-bin");

        // Not found anywhere → error lists both candidates.
        let err = find_runtime_lib_for(target, target, None, Some(&exe)).unwrap_err();
        assert!(
            err.contains("libvelt_support.a") && err.contains("deps"),
            "{err}"
        );

        // Found in the parent of the exe dir (cargo test layout).
        let in_parent = tmp.join("debug").join("libvelt_support.a");
        std::fs::write(&in_parent, b"").unwrap();
        assert_eq!(
            find_runtime_lib_for(target, target, None, Some(&exe)).unwrap(),
            in_parent
        );

        // Installed layout: <prefix>/bin/velt + <prefix>/lib/<runtime lib>.
        let prefix = tmp.join("prefix");
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        std::fs::create_dir_all(prefix.join("lib")).unwrap();
        let installed = prefix.join("lib").join("libvelt_support.a");
        std::fs::write(&installed, b"").unwrap();
        let installed_exe = prefix.join("bin").join("velt");
        assert_eq!(
            find_runtime_lib_for(target, target, None, Some(&installed_exe)).unwrap(),
            installed
        );

        // Next to the exe wins over the parent.
        let beside = deps.join("libvelt_support.a");
        std::fs::write(&beside, b"").unwrap();
        assert_eq!(
            find_runtime_lib_for(target, target, None, Some(&exe)).unwrap(),
            beside
        );

        // $VELT_SUPPORT_LIB wins over everything; must exist.
        let custom = tmp.join("custom.a");
        std::fs::write(&custom, b"").unwrap();
        assert_eq!(
            find_runtime_lib_for(target, target, Some(custom.clone()), Some(&exe)).unwrap(),
            custom
        );
        assert!(
            find_runtime_lib_for(target, target, Some(tmp.join("missing.a")), Some(&exe)).is_err()
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_missing_system_linker_says_why_the_bundled_one_was_not_used() {
        let why = "no link kit for `x86_64-pc-windows-msvc` (looked in C:\\velt\\lib\\targets\\x86_64-pc-windows-msvc)";
        let msvc = "could not find the MSVC linker (link.exe). Install Visual Studio …".to_string();
        assert_eq!(
            with_bundled_reason(msvc.clone(), Some(why)),
            format!("{msvc}\n(the bundled linker cannot be used: {why})")
        );
        let cc = "failed to run linker `cc`: No such file or directory (os error 2)".to_string();
        assert!(with_bundled_reason(cc, Some(why)).ends_with(&format!("cannot be used: {why})")));
        // A link that ran and failed is the linker's own error; with no fallback, nothing to add.
        let undefined = "linker `cc` failed (exit code 1)\nundefined symbol: foo".to_string();
        assert_eq!(with_bundled_reason(undefined.clone(), Some(why)), undefined);
        assert_eq!(with_bundled_reason(msvc.clone(), None), msvc);
    }

    #[test]
    fn other_targets_use_their_target_packs_only() {
        let tmp = std::env::temp_dir().join(format!("velt_link_packs_{}", std::process::id()));
        let prefix = tmp.join("prefix");
        let host = "x86_64-unknown-linux-gnu";
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        // The host's runtimes; every Linux target's has the same file names.
        std::fs::create_dir_all(prefix.join("lib")).unwrap();
        std::fs::write(prefix.join("lib/libvelt_support.a"), b"").unwrap();
        let exe = prefix.join("bin/velt");
        assert_eq!(
            find_runtime_lib_for(host, host, None, Some(&exe)).unwrap(),
            prefix.join("lib/libvelt_support.a")
        );
        // WASI's too (an installed toolchain has no other).
        for target in [
            "x86_64-unknown-linux-musl",
            "aarch64-unknown-linux-gnu",
            "wasm32-wasip1",
        ] {
            let err = find_runtime_lib_for(target, host, None, Some(&exe)).unwrap_err();
            assert!(err.contains(&format!("velt target add {target}")), "{err}");
            let pack = prefix.join("lib/targets").join(target);
            std::fs::create_dir_all(&pack).unwrap();
            std::fs::write(pack.join(runtime_lib_name(target)), b"").unwrap();
            assert_eq!(
                find_runtime_lib_for(target, host, None, Some(&exe)).unwrap(),
                pack.join(runtime_lib_name(target))
            );
        }
        // A Windows target's runtime is `velt_support.lib`, in its pack too.
        let windows = "x86_64-pc-windows-msvc";
        assert!(find_runtime_lib_for(windows, host, None, Some(&exe)).is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
