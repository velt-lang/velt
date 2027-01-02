//! WebAssembly linking with `wasm-ld`: program object + `libvelt_support.a` → `.wasm` module.
//! That archive is LLVM's compiler-rt helpers for the target (what LLVM's code and wasi-libc call
//! and wasi-libc lacks, such as `__multi3` and the 128-bit float ones; crates/velt_support); std
//! and wasi-libc are the rest.
//!
//! - `wasm32-wasip1`: a WASI command module. wasi-libc's `crt1-command.o` provides `_start`
//!   (which calls the program's `__main_void`) and `libc.a` what std's
//!   `declare c` functions need. Both come from `$VELT_WASI_SYSROOT` (a directory holding them,
//!   e.g. wasi-sdk's `share/wasi-sysroot/lib/wasm32-wasip1`), else from beside the runtime
//!   library (the target pack `velt target add wasm32-wasip1` installs in
//!   `<prefix>/lib/targets/wasm32-wasip1/` ships them, so an installed toolchain needs no Rust),
//!   else from the self-contained copy rustup installs with `rustup target add wasm32-wasip1`
//!   (a checkout).
//! - `wasm32-unknown-unknown`: a browser module without entry point; it exports `velt_start`,
//!   `memory`, the turns the host drives and what the JS glue converts host functions' values
//!   with, and imports its host
//!   services from the JS glue (`crates/veltc/js/velt_web.mjs`). Its allocator is the same
//!   `libc.a`'s, found the same way; an installed toolchain has it beside the runtime library in
//!   `<prefix>/lib/wasm32-unknown-unknown/`. What std calls of it there imports nothing.
//!
//! The linker is `$VELT_LINKER`, else the toolchain's bundled lld or the `rust-lld` of the active
//! Rust toolchain (`-flavor wasm`), else `wasm-ld` on `PATH`. lld comes first because it matches
//! the wasi-libc that rustup installs: a newer libc needs a linker at least as new (an older
//! system `wasm-ld` fails with undefined symbols such as `__wasm_first_page_end`). The stack is 8 MiB like a native main
//! thread (wasm-ld's default is 64 KiB, too small for recursive programs).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{run_linker, wasm_host, LinkRequest};

/// File name of the WebAssembly runtime library: velt_support's archive for the target.
pub const RUNTIME_LIB_NAME: &str = "libvelt_support.a";

const STACK_SIZE: &str = "stack-size=8388608";

/// Exports a function that the link has; names one that it lacks without an error.
const IF_DEFINED: &str = "--export-if-defined=";

/// What a browser module exports besides `memory`: its entry, the turns the JS host drives
/// (std/lang/hooks/sched_host.velt: only a program that runs tasks has them, and the glue calls
/// them only for one), and std's functions the JS glue converts host functions' values with
/// (std/host/rt.velt: only a program whose host functions pass strings or byte arrays has them,
/// and the glue calls them only for one).
const BROWSER_EXPORTS: &[&str] = &[
    "--export=velt_start",
    "--export-if-defined=velt_turn",
    "--export-if-defined=velt_flush",
    "--export-if-defined=velt_settle",
    // The shadow stack pointer, so a host can check that the turns leave it where it was.
    "--export=__stack_pointer",
    "--export-if-defined=velt_host_str_ptr",
    "--export-if-defined=velt_host_str_len",
    "--export-if-defined=velt_host_alloc",
    "--export-if-defined=velt_host_str_new",
    "--export-if-defined=velt_host_bytes_new",
];

/// What a browser module of several threads (`wasm32-unknown-unknown-threads`,
/// docs/internals/design/wasm-threads.md) has besides [`BROWSER_EXPORTS`]: a shared memory, which
/// the glue makes and every thread's instance imports, and what a thread's instance starts with:
/// its thread-local values (velt_codegen_llvm `function/tls.rs`), its stack pointer and where its
/// stack ends (velt_codegen_llvm `llc/stack_guard.rs`), and the table its
/// first function is in.
const THREAD_ARGS: &[&str] = &[
    "--import-memory",
    "--shared-memory",
    "--initial-memory=33554432",
    "--max-memory=2147483648",
    "--export=velt_tls_base",
    "--export=velt_tls_start",
    "--export=velt_tls_first",
    "--export=velt_stack_low",
    "--export-table",
];

/// The two supported WebAssembly flavors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WasmFlavor {
    /// `wasm32-wasip1` (`wasm32-wasi`): WASI command modules.
    Wasi,
    /// `wasm32-unknown-unknown`: browser modules driven by the JS glue.
    Browser,
}

impl WasmFlavor {
    /// Classify a target triple; `None` for non-WebAssembly targets.
    pub fn from_triple(target: &str) -> Option<WasmFlavor> {
        match target.trim() {
            "wasm32-wasip1" | "wasm32-wasi" | "wasm32-unknown-wasip1" => Some(WasmFlavor::Wasi),
            "wasm32-unknown-unknown" | "wasm32-unknown-unknown-threads" => {
                Some(WasmFlavor::Browser)
            }
            _ => None,
        }
    }

    /// The Rust target triple the runtime library is built for.
    pub fn rust_triple(self) -> &'static str {
        match self {
            WasmFlavor::Wasi => "wasm32-wasip1",
            WasmFlavor::Browser => "wasm32-unknown-unknown",
        }
    }
}

/// Link a WebAssembly module (see the module docs).
pub fn link(req: &LinkRequest, flavor: WasmFlavor) -> Result<(), String> {
    if !req.native.is_empty() {
        return Err("native libraries of packages cannot be linked into WebAssembly".into());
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
    let all = args(req, flavor)?;
    let run = |args: &[OsString]| {
        let (mut cmd, flavor_args) = find_wasm_ld()?;
        cmd.args(flavor_args);
        cmd.args(args);
        run_linker(cmd).map_err(explain_missing_symbols)
    };
    if !req.release || flavor != WasmFlavor::Browser {
        return run(&all);
    }
    // First without what the glue calls for some modules only, then with what this one needs of it, and
    // again as long as that brings in something that needs more.
    let mut needed: Vec<&str> = vec![];
    loop {
        let left_out = |a: &&OsString| {
            let name = a.to_str().and_then(|a| a.strip_prefix(IF_DEFINED));
            name.is_some_and(|n| wasm_host::ASKED.contains(&n) && !needed.contains(&n))
        };
        let args: Vec<OsString> = (all.iter().filter(|a| !left_out(a)).cloned()).collect();
        run(&args)?;
        let module = std::fs::read(req.output)
            .map_err(|e| format!("cannot read {}: {e}", req.output.display()))?;
        let more = wasm_host::needed(&module);
        if more.iter().all(|n| needed.contains(n)) {
            return Ok(());
        }
        needed.extend(more);
    }
}

fn args(req: &LinkRequest, flavor: WasmFlavor) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = vec!["-o".into(), req.output.into()];
    let libc = match flavor {
        WasmFlavor::Wasi => {
            let sysroot = wasi_libc_dir(req.runtime_lib, flavor)?;
            args.push(sysroot.join("crt1-command.o").into());
            sysroot
        }
        WasmFlavor::Browser => {
            args.push("--no-entry".into());
            args.extend(BROWSER_EXPORTS.iter().map(OsString::from));
            if req.target.trim().ends_with("-threads") {
                args.extend(THREAD_ARGS.iter().map(OsString::from));
            }
            wasi_libc_dir(req.runtime_lib, flavor)?
        }
    };
    args.extend(req.objects.iter().map(OsString::from));
    args.push(req.runtime_lib.into());
    args.push(libc.join("libc.a").into());
    // A signature mismatch between compiled code and the runtime would link to a trapping
    // stub; make it an error instead.
    // The stack from address 0 up, the data above it: a program that runs over its stack stops at the
    // memory's start. Above the data (older linkers' own choice) it would write into them first.
    args.extend(["-z", STACK_SIZE, "--stack-first", "--fatal-warnings"].map(OsString::from));
    if req.release {
        // The names of its functions too, as natively (`-s`): only the engine's own stack at a trap has them.
        args.push("--strip-all".into());
    }
    Ok(args)
}

/// The linker command plus the arguments that select its WebAssembly flavor.
pub fn find_wasm_ld() -> Result<(Command, Vec<&'static str>), String> {
    if let Some(cmd) = crate::linker_override() {
        return Ok((cmd, vec![]));
    }
    let rust_lld = crate::bundled::find_lld();
    let wasm_ld = || {
        let name = PathBuf::from(format!("wasm-ld{}", std::env::consts::EXE_SUFFIX));
        runs(&name).then_some(name)
    };
    match choose_linker(rust_lld, wasm_ld) {
        Some(WasmLinker::RustLld(p)) => Ok((Command::new(p), vec!["-flavor", "wasm"])),
        Some(WasmLinker::WasmLd(p)) => Ok((Command::new(p), vec![])),
        None => Err(
            "no WebAssembly linker found: the toolchain has no bundled lld; install Rust (its \
             rust-lld links wasm), put LLVM's `wasm-ld` on PATH, or set $VELT_LINKER"
                .into(),
        ),
    }
}

/// A WebAssembly linker found on this machine.
#[derive(Debug, PartialEq, Eq)]
enum WasmLinker {
    /// The bundled lld or the Rust toolchain's `rust-lld` (run with `-flavor wasm`).
    RustLld(PathBuf),
    /// A `wasm-ld` on `PATH`.
    WasmLd(PathBuf),
}

/// The Rust toolchain's linker wins over a `wasm-ld` on `PATH` (see the module docs); `wasm_ld`
/// is only probed when there is no rust-lld.
fn choose_linker(
    rust_lld: Option<PathBuf>,
    wasm_ld: impl FnOnce() -> Option<PathBuf>,
) -> Option<WasmLinker> {
    rust_lld
        .map(WasmLinker::RustLld)
        .or_else(|| wasm_ld().map(WasmLinker::WasmLd))
}

fn runs(program: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The Rust toolchain's `rust-lld`, if Rust is installed.
pub(crate) fn rust_lld() -> Option<PathBuf> {
    rust_host_bin()
        .map(|d| d.join(format!("rust-lld{}", std::env::consts::EXE_SUFFIX)))
        .filter(|p| p.is_file())
}

/// `rustc --print sysroot`.
pub(crate) fn rust_sysroot() -> Option<PathBuf> {
    let out = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    Some(PathBuf::from(text.trim())).filter(|p| p.is_dir())
}

/// `<sysroot>/lib/rustlib/<host>/bin` (rust-lld, and llvm-tools when installed).
fn rust_host_bin() -> Option<PathBuf> {
    let out = Command::new("rustc").arg("-vV").output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let host = text.lines().find_map(|l| l.strip_prefix("host: "))?.trim();
    Some(
        rust_sysroot()?
            .join("lib")
            .join("rustlib")
            .join(host)
            .join("bin"),
    )
}

/// The files of wasi-libc a WASI command links (module docs).
pub const WASI_LIBC_FILES: [&str; 2] = ["crt1-command.o", "libc.a"];

impl WasmFlavor {
    /// The files of wasi-libc a module of this flavor links.
    pub fn libc_files(self) -> &'static [&'static str] {
        match self {
            WasmFlavor::Wasi => &WASI_LIBC_FILES,
            WasmFlavor::Browser => &["libc.a"],
        }
    }
}

/// Directory with the files of wasi-libc a `flavor` program linking the runtime library
/// `runtime_lib` needs (module docs).
pub fn wasi_libc_dir(runtime_lib: &Path, flavor: WasmFlavor) -> Result<PathBuf, String> {
    let env = std::env::var_os("VELT_WASI_SYSROOT").filter(|d| !d.is_empty());
    let rustup = || rust_sysroot().map(|s| s.join("lib/rustlib/wasm32-wasip1/lib/self-contained"));
    choose_wasi_libc(env.map(PathBuf::from), runtime_lib.parent(), rustup, flavor)
}

/// [`wasi_libc_dir`]'s choice: `env` is `$VELT_WASI_SYSROOT`, `beside` the runtime library's
/// directory, `rustup` rustup's copy (asked for only when the others have none).
fn choose_wasi_libc(
    env: Option<PathBuf>,
    beside: Option<&Path>,
    rustup: impl FnOnce() -> Option<PathBuf>,
    flavor: WasmFlavor,
) -> Result<PathBuf, String> {
    let has_libc = |d: &Path| flavor.libc_files().iter().all(|f| d.join(f).is_file());
    if let Some(dir) = env {
        return if has_libc(&dir) {
            Ok(dir)
        } else {
            Err(format!(
                "$VELT_WASI_SYSROOT (`{}`) has no {}",
                dir.display(),
                flavor.libc_files().join(" + ")
            ))
        };
    }
    if let Some(dir) = beside.filter(|d| has_libc(d)) {
        return Ok(dir.to_path_buf());
    }
    rustup().filter(|d| has_libc(d)).ok_or_else(|| {
        "wasi-libc not found: install the target with `velt target add wasm32-wasip1` (from a \
         source checkout: `rustup target add wasm32-wasip1`), or set $VELT_WASI_SYSROOT to a \
         directory with crt1-command.o and libc.a"
            .into()
    })
}

/// Runtime library candidates for `flavor` next to a toolchain directory `dir` (the directory
/// of `velt`, or cargo's `target/<profile>`): cargo's cross-build layout
/// `<dir>/../<triple>/<profile>/`, the installed `<prefix>/lib/<triple>/` and, for WASI, its
/// target pack `<prefix>/lib/targets/<triple>/`.
pub fn runtime_lib_candidates(dir: &Path, flavor: WasmFlavor) -> Vec<PathBuf> {
    let triple = flavor.rust_triple();
    let mut out = vec![];
    for d in [Some(dir), dir.parent()].into_iter().flatten() {
        if let (Some(parent), Some(profile)) = (d.parent(), d.file_name()) {
            out.push(parent.join(triple).join(profile).join(RUNTIME_LIB_NAME));
        }
    }
    if let Some(prefix) = dir.parent() {
        out.push(prefix.join("lib").join(triple).join(RUNTIME_LIB_NAME));
        // WASI's comes with its target pack (`velt target add wasm32-wasip1`), with wasi-libc.
        if flavor == WasmFlavor::Wasi {
            let pack = prefix.join("lib").join("targets").join(triple);
            out.push(pack.join(RUNTIME_LIB_NAME));
        }
    }
    out
}

/// A declaration that disagrees with what std or wasi-libc defines fails with a signature
/// mismatch; say why. (What WebAssembly lacks, sockets or processes, is refused before the link:
/// velt_vir `extern_args.rs` `unavailable_diagnostics`.)
fn explain_missing_symbols(msg: String) -> String {
    if msg.contains("signature mismatch") {
        format!(
            "{msg}\nnote: a runtime function is declared with a different signature than \
             std or wasi-libc defines (a compiler bug; please report it)"
        )
    } else {
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flavors() {
        assert_eq!(
            WasmFlavor::from_triple("wasm32-wasip1"),
            Some(WasmFlavor::Wasi)
        );
        assert_eq!(
            WasmFlavor::from_triple("wasm32-wasi"),
            Some(WasmFlavor::Wasi)
        );
        assert_eq!(
            WasmFlavor::from_triple("wasm32-unknown-unknown"),
            Some(WasmFlavor::Browser)
        );
        assert_eq!(WasmFlavor::from_triple("aarch64-apple-darwin"), None);
    }

    #[test]
    fn browser_args_export_the_entry_and_the_host_glue() {
        let dir = std::env::temp_dir().join(format!("velt-browser-args-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Beside the runtime library, as in an installed toolchain.
        std::fs::write(dir.join("libc.a"), b"").unwrap();
        let in_dir = |name: &str| dir.join(name).to_string_lossy().into_owned();
        let req = LinkRequest {
            target: "wasm32-unknown-unknown",
            objects: &[PathBuf::from("p.o")],
            runtime_lib: &dir.join("rt.a"),
            output: Path::new("p.wasm"),
            release: true,
            native: &[],
            c_libs: &[],
            library: None,
        };
        let args: Vec<String> = args(&req, WasmFlavor::Browser)
            .unwrap()
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&args[..3], ["-o", "p.wasm", "--no-entry"]);
        assert_eq!(&args[3..3 + BROWSER_EXPORTS.len()], BROWSER_EXPORTS);
        assert_eq!(
            &args[3 + BROWSER_EXPORTS.len()..],
            [
                "p.o",
                in_dir("rt.a").as_str(),
                in_dir("libc.a").as_str(),
                "-z",
                STACK_SIZE,
                "--stack-first",
                "--fatal-warnings",
                "--strip-all"
            ]
        );
        assert!(args.iter().all(|a| !THREAD_ARGS.contains(&a.as_str())));
        let threads = LinkRequest {
            target: "wasm32-unknown-unknown-threads",
            ..req
        };
        let args = super::args(&threads, WasmFlavor::Browser).unwrap();
        assert!(THREAD_ARGS.iter().all(|t| args.iter().any(|a| a == t)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rust_lld_is_preferred_over_wasm_ld_on_path() {
        let lld = PathBuf::from("/rust/bin/rust-lld");
        let on_path = || Some(PathBuf::from("wasm-ld"));
        assert_eq!(
            choose_linker(Some(lld.clone()), || panic!("wasm-ld probed")),
            Some(WasmLinker::RustLld(lld))
        );
        assert_eq!(
            choose_linker(None, on_path),
            Some(WasmLinker::WasmLd("wasm-ld".into()))
        );
        assert_eq!(choose_linker(None, || None), None);
    }

    #[test]
    fn runtime_lib_search_paths() {
        let dir = Path::new("/w/target/debug");
        let c = runtime_lib_candidates(dir, WasmFlavor::Wasi);
        assert_eq!(
            c[0],
            Path::new("/w/target/wasm32-wasip1/debug/libvelt_support.a")
        );
        // Test binaries live in target/<profile>/deps.
        let c = runtime_lib_candidates(&dir.join("deps"), WasmFlavor::Browser);
        assert!(c.contains(&PathBuf::from(
            "/w/target/wasm32-unknown-unknown/debug/libvelt_support.a"
        )));
        // An installed toolchain's WASI runtime is in its target pack; the browser's is not.
        let bin = Path::new("/opt/velt/bin");
        let pack = PathBuf::from("/opt/velt/lib/targets/wasm32-wasip1/libvelt_support.a");
        assert!(runtime_lib_candidates(bin, WasmFlavor::Wasi).contains(&pack));
        assert!(!runtime_lib_candidates(bin, WasmFlavor::Browser)
            .iter()
            .any(|p| p.to_string_lossy().contains("targets")));
        assert!(explain_missing_symbols("signature mismatch: f".into()).contains("compiler bug"));
        let undefined = "undefined symbol: velt_net_listen".to_string();
        assert_eq!(explain_missing_symbols(undefined.clone()), undefined);
    }

    /// wasi-libc comes from `$VELT_WASI_SYSROOT`, else from beside the runtime (the target
    /// pack), else from rustup; without any, the error names the command that installs it.
    #[test]
    fn wasi_libc_is_found_in_the_target_pack_first() {
        let root = std::env::temp_dir().join(format!("velt-wasi-libc-{}", std::process::id()));
        let pack = root.join("pack");
        let rustup = root.join("rustup");
        let empty = root.join("empty");
        for d in [&pack, &rustup, &empty] {
            std::fs::create_dir_all(d).unwrap();
        }
        for d in [&pack, &rustup] {
            for f in WASI_LIBC_FILES {
                std::fs::write(d.join(f), b"").unwrap();
            }
        }
        let choose_wasi_libc =
            |env: Option<PathBuf>, beside: Option<&Path>, rustup: &dyn Fn() -> Option<PathBuf>| {
                choose_wasi_libc(env, beside, rustup, WasmFlavor::Wasi)
            };
        let no_rustup = || -> Option<PathBuf> { None };
        let ask = || Some(rustup.clone());
        assert_eq!(
            choose_wasi_libc(None, Some(&pack), &|| panic!("rustup asked")),
            Ok(pack.clone())
        );
        assert_eq!(
            choose_wasi_libc(None, Some(&empty), &ask),
            Ok(rustup.clone())
        );
        assert_eq!(
            choose_wasi_libc(Some(rustup.clone()), Some(&pack), &no_rustup),
            Ok(rustup.clone())
        );
        assert!(
            choose_wasi_libc(Some(empty.clone()), Some(&pack), &no_rustup)
                .unwrap_err()
                .contains("VELT_WASI_SYSROOT")
        );
        let err = choose_wasi_libc(None, Some(&empty), &no_rustup).unwrap_err();
        assert!(err.contains("velt target add wasm32-wasip1"), "{err}");
        // A JS host's module needs no start file.
        std::fs::write(empty.join("libc.a"), b"").unwrap();
        let browser =
            |env| super::choose_wasi_libc(env, Some(&empty), || None, WasmFlavor::Browser);
        assert_eq!(browser(None), Ok(empty.clone()));
        let err = browser(Some(root.clone())).unwrap_err();
        assert!(err.ends_with("has no libc.a"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
