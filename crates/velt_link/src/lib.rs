//! Native linking: object files + velt_rt staticlib → executable, per platform.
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
//! - Debug builds may link the runtime as a shared library instead ([`shared`]): the
//!   `runtime_lib` of a [`LinkRequest`] then names it (see [`find_shared_runtime_lib`]).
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

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod bundled;
mod fast_ld;
mod hook_library;
mod host;
pub mod kit;
mod lld;
mod macos_ld;
mod native;
mod runtime_profile;
mod shared;
mod system;
pub mod wasm;

pub use hook_library::{hook_library_extension, link_hook_library};
pub use host::{host_triple, same_target};
pub use native::NativeLink;
pub use runtime_profile::{
    read_runtime_lib_profile, runtime_lib_is_debug, runtime_lib_profile, RuntimeProfile,
};
pub use shared::shared_runtime_lib_name;
pub(crate) use system::{
    find_system_linker, msvc_args, msvc_linker, platform, unix_args, unix_linker,
};

/// Everything needed to link one executable.
pub struct LinkRequest<'a> {
    /// Target triple.
    pub target: &'a str,
    /// Object files to link.
    pub objects: &'a [PathBuf],
    /// Path to the velt_rt static library (`velt_rt.lib` / `libvelt_rt.a`), or to the shared
    /// runtime ([`shared_runtime_lib_name`]: linked dynamically).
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
    /// An archive a link against the shared runtime searches last, for what the objects call
    /// and neither the shared runtime nor a C library defines: the static runtime, for
    /// mimalloc's functions std's heap hooks call (`mi_malloc`, …) and the outline-atomics
    /// helpers (`__aarch64_*`) LLVM's code calls on arm64 Linux ([`shared::helpers_arg`]). The linker takes only the members that define a symbol still
    /// undefined there. Never among `objects`, where it would bring the runtime a second time.
    /// A link of the static runtime ignores it.
    pub helpers_lib: Option<&'a Path>,
}

/// Operating-system family a target triple links for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOs {
    /// MSVC toolchain (`link.exe`).
    Windows,
    /// Apple `cc`/`ld64`.
    MacOs,
    /// GNU/Linux `cc`.
    Linux,
}

impl TargetOs {
    /// Classify a target triple (`x86_64-pc-windows-msvc`, `aarch64-apple-darwin`, ...).
    pub fn from_triple(target: &str) -> Option<TargetOs> {
        if target.contains("windows") {
            Some(TargetOs::Windows)
        } else if target.contains("apple") || target.contains("darwin") || target.contains("macos")
        {
            Some(TargetOs::MacOs)
        } else if target.contains("linux") {
            Some(TargetOs::Linux)
        } else {
            None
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

/// CONTRACT: produce an executable. Error string should include the linker's stderr.
pub fn link(req: &LinkRequest) -> Result<(), String> {
    if let Some(flavor) = wasm::WasmFlavor::from_triple(req.target) {
        return wasm::link(req, flavor);
    }
    let os = TargetOs::from_triple(req.target)
        .ok_or_else(|| format!("unsupported target `{}`", req.target))?;
    let choice = bundled::choose(bundled::Request::from_env(), || bundled::find(req.target))?;
    if os != TargetOs::host() && !matches!(choice, bundled::Choice::Bundled(_)) {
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
    match choice {
        bundled::Choice::Bundled(b) => link_with_bundled(req, &b, os),
        _ => link_with_system(req, os)
            .map_err(|e| with_bundled_reason(e, why_not_bundled.as_deref())),
    }
}

/// The system linker's link (`link.exe`, `cc`).
fn link_with_system(req: &LinkRequest, os: TargetOs) -> Result<(), String> {
    let shared = shared::is_shared(req.runtime_lib, os);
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
                Some(lld) => run_coff_linker(lld, args.clone(), req.output).is_ok(),
                None => false,
            };
            if !linked {
                run_coff_linker(cmd, args, req.output)?;
            }
            if shared {
                shared::place_dll(req.runtime_lib, req.output)?;
            }
            native::place_dlls(req.native, req.output)
        }
        TargetOs::Linux | TargetOs::MacOs => {
            let args = unix_args(req, os);
            let fast = fast_ld::applies(os, linker_override().is_some())
                .then(fast_ld::fast)
                .flatten();
            // Kept to the end of the link: it may hold a directory the link reads.
            if let Some(fast) = &fast {
                let mut cmd = unix_linker();
                cmd.args(&fast.args).args(&args);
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

fn link_with_bundled(req: &LinkRequest, b: &bundled::Bundled, os: TargetOs) -> Result<(), String> {
    let mut cmd = b.command(lld::flavor(b.kit.kind));
    let args = lld::args(req, &b.kit)?;
    if os == TargetOs::Windows {
        run_coff_linker(cmd, args, req.output)?;
    } else {
        cmd.args(args);
        run_linker(cmd)?;
    }
    if os == TargetOs::Windows {
        if shared::is_shared(req.runtime_lib, os) {
            shared::place_dll(req.runtime_lib, req.output)?;
        }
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

/// A command line Windows starts safely (its limit is 32,767 characters): a link with more goes
/// through a response file. A debug build linking std cache objects has one path per std function.
const COMMAND_LINE_LIMIT: usize = 24_000;

/// Run a linker taking Windows' arguments (`link.exe`, `lld-link`): when Windows runs it and they
/// won't fit a command line, from a response file beside `output`.
fn run_coff_linker(mut cmd: Command, args: Vec<OsString>, output: &Path) -> Result<(), String> {
    let length: usize = args.iter().map(|a| a.len() + 3).sum();
    if !cfg!(windows) || length < COMMAND_LINE_LIMIT {
        cmd.args(args);
        return run_linker(cmd);
    }
    let mut name = output.as_os_str().to_owned();
    name.push(".link.rsp");
    let file = PathBuf::from(name);
    std::fs::write(&file, response_file(&args))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let mut at = OsString::from("@");
    at.push(&file);
    cmd.arg(at);
    let linked = run_linker(cmd);
    let _ = std::fs::remove_file(&file);
    linked
}

/// `args` as a response file, one quoted argument per line, in the UTF-16 with a byte order mark
/// that both `link.exe` and `lld-link` read. Backslashes are literal unless they come before a
/// quote, as the closing one does after a directory's trailing `\`: doubled there.
fn response_file(args: &[OsString]) -> Vec<u8> {
    let mut text = String::new();
    for a in args {
        text.push('"');
        let mut backslashes = 0;
        for c in a.to_string_lossy().chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    text.extend(std::iter::repeat_n('\\', backslashes + 1));
                    backslashes = 0;
                }
                _ => backslashes = 0,
            }
            text.push(c);
        }
        text.extend(std::iter::repeat_n('\\', backslashes));
        text.push_str("\"\r\n");
    }
    let mut bytes = vec![0xff, 0xfe];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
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

/// CONTRACT: locate the runtime library. Order: `$VELT_RT_LIB`, then next to the current
/// executable (cargo puts `velt_rt.lib`/`libvelt_rt.a` in `target/<profile>/`), then the
/// installed layout (`<prefix>/bin/velt` + `<prefix>/lib/<runtime lib>`).
pub fn find_runtime_lib(target: &str) -> Result<PathBuf, String> {
    let env = std::env::var_os("VELT_RT_LIB").filter(|s| !s.is_empty());
    let exe = std::env::current_exe().ok();
    find_runtime_lib_in(target, env.map(PathBuf::from), exe.as_deref())
}

/// Testable core of [`find_runtime_lib`]: `env` is `$VELT_RT_LIB`, `exe` the current executable.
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
                "$VELT_RT_LIB points to `{}`, which does not exist",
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
            format!("`cargo build -p velt_rt_wasm --target {target}`")
        } else {
            format!(
                "`cargo build -p velt_rt --target {target}`, then `velt-kit build --target \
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
        Some(f) => format!("cargo build -p velt_rt_wasm --target {}", f.rust_triple()),
        None => "cargo build -p velt_rt".into(),
    };
    Err(format!(
        "could not find the Velt runtime library `{name}`; searched:\n{}\nbuild it with `{build}` or set $VELT_RT_LIB",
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

/// The shared runtime library for `target` (what debug builds link, see [`shared`]), found where
/// [`find_runtime_lib`] looks for the static one; `None` when it is not there, for WebAssembly,
/// when `$VELT_RT_LIB` names a specific (static) runtime, or when `$VELT_RT_LINK=static`.
pub fn find_shared_runtime_lib(target: &str) -> Option<PathBuf> {
    let forced_static = std::env::var_os("VELT_RT_LINK").is_some_and(|v| v == "static");
    let explicit = std::env::var_os("VELT_RT_LIB").is_some_and(|v| !v.is_empty());
    if forced_static || explicit {
        return None;
    }
    let exe = std::env::current_exe().ok();
    find_shared_runtime_lib_in(target, exe.as_deref())
}

/// Whether `runtime_lib` is the shared runtime for `target` (linked dynamically by [`link`]).
pub fn is_shared_runtime_lib(runtime_lib: &Path, target: &str) -> bool {
    TargetOs::from_triple(target).is_some_and(|os| shared::is_shared(runtime_lib, os))
}

/// Testable core of [`find_shared_runtime_lib`]: `exe` is the current executable.
pub fn find_shared_runtime_lib_in(target: &str, exe: Option<&Path>) -> Option<PathBuf> {
    find_shared_runtime_lib_for(target, &host_triple(), exe)
}

/// [`find_shared_runtime_lib_in`] on a host `host`: only the host target links the shared
/// runtime (a build for another target links its static runtime; musl has no shared one).
fn find_shared_runtime_lib_for(target: &str, host: &str, exe: Option<&Path>) -> Option<PathBuf> {
    if wasm::WasmFlavor::from_triple(target).is_some()
        || target.contains("musl")
        || !same_target(target, host)
    {
        return None;
    }
    let name = shared_runtime_lib_name(TargetOs::from_triple(target)?);
    native_search_dirs(exe)
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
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
        assert_eq!(TargetOs::from_triple("wasm32-unknown-unknown"), None);
        assert_eq!(runtime_lib_name("x86_64-pc-windows-msvc"), "velt_rt.lib");
        assert_eq!(
            runtime_lib_name("aarch64-unknown-linux-gnu"),
            "libvelt_rt.a"
        );
        assert!(find_linker("riscv64-unknown-none")
            .unwrap_err()
            .contains("unsupported target"));
        assert_eq!(runtime_lib_name("wasm32-wasip1"), "libvelt_rt_wasm.a");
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
            helpers_lib: None,
        })
        .unwrap_err();
        assert!(err.contains("cross-OS linking"), "{err}");
    }

    #[test]
    fn a_response_file_holds_each_argument_quoted_in_utf16() {
        let args = [
            OsString::from("/OUT:C:\\a b\\c.exe"),
            OsString::from("x.obj"),
        ];
        let bytes = response_file(&args);
        assert_eq!(bytes[..2], [0xff, 0xfe]);
        let units: Vec<u16> = (bytes[2..].chunks(2))
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let text = String::from_utf16(&units).unwrap();
        assert_eq!(text, "\"/OUT:C:\\a b\\c.exe\"\r\n\"x.obj\"\r\n");
    }

    #[test]
    fn a_response_file_keeps_a_closing_quote_after_backslashes() {
        let text = |arg: &str| {
            let bytes = response_file(&[OsString::from(arg)]);
            let units: Vec<u16> = (bytes[2..].chunks(2))
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            String::from_utf16(&units).unwrap()
        };
        assert_eq!(text("/LIBPATH:C:\\kit\\"), "\"/LIBPATH:C:\\kit\\\\\"\r\n");
        assert_eq!(text("a\\\"b"), "\"a\\\\\\\"b\"\r\n");
        assert_eq!(text("a\\b"), "\"a\\b\"\r\n");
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
            err.contains("libvelt_rt.a") && err.contains("deps"),
            "{err}"
        );

        // Found in the parent of the exe dir (cargo test layout).
        let in_parent = tmp.join("debug").join("libvelt_rt.a");
        std::fs::write(&in_parent, b"").unwrap();
        assert_eq!(
            find_runtime_lib_for(target, target, None, Some(&exe)).unwrap(),
            in_parent
        );

        // Installed layout: <prefix>/bin/velt + <prefix>/lib/<runtime lib>.
        let prefix = tmp.join("prefix");
        std::fs::create_dir_all(prefix.join("bin")).unwrap();
        std::fs::create_dir_all(prefix.join("lib")).unwrap();
        let installed = prefix.join("lib").join("libvelt_rt.a");
        std::fs::write(&installed, b"").unwrap();
        let installed_exe = prefix.join("bin").join("velt");
        assert_eq!(
            find_runtime_lib_for(target, target, None, Some(&installed_exe)).unwrap(),
            installed
        );

        // Next to the exe wins over the parent.
        let beside = deps.join("libvelt_rt.a");
        std::fs::write(&beside, b"").unwrap();
        assert_eq!(
            find_runtime_lib_for(target, target, None, Some(&exe)).unwrap(),
            beside
        );

        // $VELT_RT_LIB wins over everything; must exist.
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
        std::fs::write(prefix.join("lib/libvelt_rt.a"), b"").unwrap();
        std::fs::write(prefix.join("lib/libvelt_rt_shared.so"), b"").unwrap();
        let exe = prefix.join("bin/velt");
        assert_eq!(
            find_runtime_lib_for(host, host, None, Some(&exe)).unwrap(),
            prefix.join("lib/libvelt_rt.a")
        );
        assert!(find_shared_runtime_lib_for(host, host, Some(&exe)).is_some());
        // WASI's too (an installed toolchain has no other).
        for target in [
            "x86_64-unknown-linux-musl",
            "aarch64-unknown-linux-gnu",
            "wasm32-wasip1",
        ] {
            let err = find_runtime_lib_for(target, host, None, Some(&exe)).unwrap_err();
            assert!(err.contains(&format!("velt target add {target}")), "{err}");
            assert_eq!(find_shared_runtime_lib_for(target, host, Some(&exe)), None);
            let pack = prefix.join("lib/targets").join(target);
            std::fs::create_dir_all(&pack).unwrap();
            std::fs::write(pack.join(runtime_lib_name(target)), b"").unwrap();
            assert_eq!(
                find_runtime_lib_for(target, host, None, Some(&exe)).unwrap(),
                pack.join(runtime_lib_name(target))
            );
        }
        // A Windows target's runtime is `velt_rt.lib`, in its pack too.
        let windows = "x86_64-pc-windows-msvc";
        assert!(find_runtime_lib_for(windows, host, None, Some(&exe)).is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn shared_runtime_lookup() {
        let tmp = std::env::temp_dir().join(format!("velt_link_shared_{}", std::process::id()));
        let deps = tmp.join("debug").join("deps");
        std::fs::create_dir_all(&deps).unwrap();
        let target = "x86_64-unknown-linux-gnu";
        let exe = deps.join("test-bin");
        assert_eq!(
            find_shared_runtime_lib_for(target, target, Some(&exe)),
            None
        );
        let lib = tmp.join("debug").join("libvelt_rt_shared.so");
        std::fs::write(&lib, b"").unwrap();
        assert_eq!(
            find_shared_runtime_lib_for(target, target, Some(&exe)),
            Some(lib)
        );
        assert_eq!(
            find_shared_runtime_lib_for("wasm32-wasip1", "wasm32-wasip1", Some(&exe)),
            None
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
