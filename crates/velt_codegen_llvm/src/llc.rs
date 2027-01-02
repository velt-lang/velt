//! Compiling IR for the WebAssembly targets with LLVM's `opt` + `llc`, or else the clang of the
//! pinned zig.
//!
//! The system clang is not used for WebAssembly: Apple's clang is built without the WebAssembly
//! backend, while rustup's `llvm-tools` component (`rustup component add llvm-tools`) ships
//! `opt`/`llc` with it on every host. Search order for the directory holding both tools:
//! `$VELT_LLVM_BIN`, the active Rust toolchain's `lib/rustlib/<host>/bin`, `PATH`, then Homebrew's
//! LLVM. A candidate counts only if `llc --version` reports LLVM 16+ with a `wasm32` target. The
//! result is cached per process. A program of several threads needs LLVM 19+.
//!
//! Without them (a release installed on a machine with no Rust, #2587), the IR goes to `zig cc`:
//! the zig the toolchain downloads on first use for C headers and sources, whose clang has every
//! LLVM backend. The command registers how to get it ([`set_zig`]), as this crate doesn't
//! download anything. `$VELT_LLVM_BIN` stays final: when set, zig is not tried.

mod locals;
mod parts;
pub(crate) mod stack_guard;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use crate::clang::run_piped;
use crate::target::Target;
use crate::CodegenResult;

/// Oldest LLVM whose IR parser accepts what the backend emits (see `clang`).
const MIN_LLVM_MAJOR: u32 = 16;

/// The oldest one for a program of several threads: older ones can't read `getelementptr inbounds nuw`
/// (function/tls.rs), and LLVM 18's debug code fills the engine's stack before the program's own ends, so
/// that the engine stops it and not the guard (`stack_guard`), which writes out what it printed.
const MIN_THREADS_MAJOR: u32 = 19;

/// `opt` and `llc` from one LLVM installation.
#[derive(Clone, Debug)]
pub struct LlvmTools {
    /// The IR optimizer.
    pub opt: PathBuf,
    /// The static compiler (IR → object file).
    pub llc: PathBuf,
    /// Their LLVM's major version.
    major: u32,
}

impl LlvmTools {
    /// Can they compile a program for `target`?
    fn compile(&self, target: &Target) -> bool {
        !target.threads || self.major >= MIN_THREADS_MAJOR
    }
}

/// Gives the path of the pinned zig, downloading it on first use: see [`set_zig`].
pub type ZigSource = fn() -> Result<PathBuf, String>;

static ZIG: OnceLock<ZigSource> = OnceLock::new();

/// Registers how to get the pinned zig, whose clang compiles native IR (`clang_zig`) and
/// WebAssembly when no `llc` and `opt` are found. Called once by the command, before code
/// generation; later calls are ignored.
pub fn set_zig(source: ZigSource) {
    let _ = ZIG.set(source);
}

/// How to get the pinned zig, if the command registered it.
pub(crate) fn zig_source() -> Option<ZigSource> {
    ZIG.get().copied()
}

/// The LLVM tools used for WebAssembly targets, if any were found.
pub fn find_wasm_tools() -> Option<LlvmTools> {
    static FOUND: OnceLock<Option<LlvmTools>> = OnceLock::new();
    FOUND.get_or_init(search).clone()
}

fn search() -> Option<LlvmTools> {
    let exe = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Some(dir) = std::env::var_os("VELT_LLVM_BIN").filter(|d| !d.is_empty()) {
        // An explicit choice is final.
        return usable(
            &Path::new(&dir).join(exe("llc")),
            &Path::new(&dir).join(exe("opt")),
        );
    }
    let mut dirs: Vec<PathBuf> = rust_toolchain_bin().into_iter().collect();
    dirs.push(PathBuf::new()); // PATH
    if !cfg!(windows) {
        dirs.push("/opt/homebrew/opt/llvm/bin".into());
        dirs.push("/usr/local/opt/llvm/bin".into());
    }
    dirs.iter()
        .find_map(|d| usable(&d.join(exe("llc")), &d.join(exe("opt"))))
}

/// `<sysroot>/lib/rustlib/<host>/bin` of the `rustc` on `PATH` (where `llvm-tools` installs).
fn rust_toolchain_bin() -> Option<PathBuf> {
    let out = Command::new("rustc")
        .args(["--print", "sysroot"])
        .output()
        .ok()?;
    let sysroot = String::from_utf8(out.stdout).ok()?;
    let host = Command::new("rustc").arg("-vV").output().ok()?;
    let host = String::from_utf8(host.stdout).ok()?;
    let triple = host.lines().find_map(|l| l.strip_prefix("host: "))?;
    Some(
        Path::new(sysroot.trim())
            .join("lib")
            .join("rustlib")
            .join(triple.trim())
            .join("bin"),
    )
}

fn usable(llc: &Path, opt: &Path) -> Option<LlvmTools> {
    let out = Command::new(llc).arg("--version").output().ok()?;
    let banner = String::from_utf8_lossy(&out.stdout);
    let major = llvm_major(&banner).filter(|m| *m >= MIN_LLVM_MAJOR)?;
    let ok = out.status.success() && banner.contains("wasm32");
    let opt_runs = Command::new(opt)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    (ok && opt_runs).then(|| LlvmTools {
        opt: opt.to_path_buf(),
        llc: llc.to_path_buf(),
        major,
    })
}

/// The major version in `llc --version` output (`LLVM version 22.1.8-rust-1.98.1-stable`).
fn llvm_major(banner: &str) -> Option<u32> {
    let rest = banner.split("LLVM version ").nth(1)?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// Compile `ir` to a WebAssembly object file, optimized (release) or not. A debug build whose
/// object has a function with more locals than an engine takes is compiled again so that it has
/// fewer (`locals`).
pub(crate) fn compile(ir: &str, target: &Target, optimize: bool) -> CodegenResult<Vec<u8>> {
    if optimize {
        return compile_at(ir, target, None);
    }
    let obj = compile_at(ir, target, Some("-O0"))?;
    match locals::too_many(&obj) {
        true => compile_at(&locals::all_optnone(ir), target, Some("-O1")),
        false => Ok(obj),
    }
}

/// Compile `ir`, a module of a release build, to WebAssembly object files: `opt` takes it whole,
/// and `llc` what comes of it in parts when it is large (`parts`), at most `at_once` side by side.
/// `tag` tells the module from the others of its program (empty: it is the only one).
pub(crate) fn compile_parts(
    ir: String,
    target: &Target,
    tag: &str,
    at_once: usize,
) -> CodegenResult<Vec<Vec<u8>>> {
    let Some(tools) = find_wasm_tools().filter(|t| t.compile(target)) else {
        // Without tools, or with zig, whose clang does both steps.
        return Ok(vec![compile_at(&ir, target, None)?]);
    };
    let optimized = optimize(&tools, &ir, target, true)?;
    drop(ir);
    let optimized = String::from_utf8(optimized)
        .map_err(|e| format!("codegen: opt wrote text that is no UTF-8: {e}"))?;
    let Some(parts) = parts::Parts::of(&optimized, part_bytes()) else {
        return Ok(vec![assemble(&tools, optimized.as_bytes(), target, "-O3")?]);
    };
    let numbers: Vec<usize> = (0..parts.count()).collect();
    let part = |&n: &usize| assemble(&tools, parts.text(n, tag)?.as_bytes(), target, "-O3");
    crate::parallel(&numbers, at_once, part)
        .into_iter()
        .collect()
}

/// How much text of functions a part has: `$VELT_LLC_PART_KB`, for tests, which have small programs.
fn part_bytes() -> usize {
    (std::env::var("VELT_LLC_PART_KB").ok())
        .and_then(|kb| kb.parse::<usize>().ok())
        .map_or(parts::PART_BYTES, |kb| kb.max(1) << 10)
}

/// `ir` through `opt` at the release build's level, with the stacks' guard: text when `text`, or
/// for a program of several threads.
fn optimize(tools: &LlvmTools, ir: &str, target: &Target, text: bool) -> CodegenResult<Vec<u8>> {
    let mut cmd = Command::new(&tools.opt);
    cmd.args([
        opt_level(crate::clang::opt_flag()),
        &format!("-mtriple={}", target.triple),
        "-",
        "-o",
        "-",
    ])
    .args(target.threads.then_some(THREAD_FEATURES))
    .args((text || target.threads).then_some("-S"));
    let out = run_piped(cmd, ir.as_bytes(), "opt")?;
    Ok(match target.threads {
        true => stack_guard::guarded(&String::from_utf8_lossy(&out)).into_bytes(),
        false => out,
    })
}

/// The object of a module through `llc` at `level`.
fn assemble(
    tools: &LlvmTools,
    module: &[u8],
    target: &Target,
    level: &str,
) -> CodegenResult<Vec<u8>> {
    let mut cmd = Command::new(&tools.llc);
    cmd.arg(level)
        .args(["-filetype=obj", &format!("-mtriple={}", target.triple)])
        .args(target.threads.then_some(THREAD_FEATURES))
        .args(["-", "-o", "-"]);
    run_piped(cmd, module, "llc")
}

/// Compile `ir` to a WebAssembly object file: `llc` at the level `debug`, or for a release build
/// (`None`) `opt -O3` (or `$VELT_LLVM_OPT`), then `llc`.
fn compile_at(ir: &str, target: &Target, debug: Option<&'static str>) -> CodegenResult<Vec<u8>> {
    let found = find_wasm_tools();
    let Some(tools) = found.as_ref().filter(|t| t.compile(target)) else {
        let explicit = std::env::var_os("VELT_LLVM_BIN").is_some_and(|d| !d.is_empty());
        if let (false, Some(source)) = (explicit, ZIG.get()) {
            let zig = source().map_err(|e| {
                format!(
                    "WebAssembly targets need LLVM's `llc` and `opt` (`rustup component add \
                     llvm-tools`) or zig, which could not be had: {e}"
                )
            })?;
            let level = debug.unwrap_or_else(crate::clang::opt_flag);
            return compile_with_zig(&zig, ir, target, level);
        }
        if let Some(old) = found {
            bail!("{}", too_old(&old));
        }
        bail!(
            "WebAssembly targets need LLVM's `llc` and `opt` with the WebAssembly backend: run \
             `rustup component add llvm-tools`, or set $VELT_LLVM_BIN to an LLVM {MIN_LLVM_MAJOR}+ \
             bin directory"
        )
    };
    let Some(level) = debug else {
        let module = optimize(tools, ir, target, false)?;
        return assemble(tools, &module, target, "-O3");
    };
    match target.threads {
        true => assemble(tools, stack_guard::guarded(ir).as_bytes(), target, level),
        false => assemble(tools, ir.as_bytes(), target, level),
    }
}

/// `opt`'s level for clang's `flag`. The ones for size are no levels of a newer `opt` ("The
/// optimization level "Os" is no longer supported. Use O2 in conjunction with the optsize
/// attribute instead"): the functions carry the attributes (`Target::function_attributes`).
fn opt_level(flag: &'static str) -> &'static str {
    match flag {
        "-Os" | "-Oz" => "-O2",
        other => other,
    }
}

/// What is wrong with tools too old for a program of several threads, and what helps.
fn too_old(tools: &LlvmTools) -> String {
    format!(
        "a WebAssembly program of several threads needs LLVM {MIN_THREADS_MAJOR} or newer, and `{}` is LLVM {}: \
         run `rustup component add llvm-tools`, or set $VELT_LLVM_BIN to the bin directory of a newer one",
        tools.llc.display(),
        tools.major
    )
}

/// The features of a program of several threads: atomic instructions, without which LLVM lowers
/// atomic operations to plain ones and the linker refuses to share the memory, and the bulk ones,
/// with which the linker lays that memory out once.
const THREAD_FEATURES: &str = "-mattr=+atomics,+bulk-memory";

/// zig's name for a WebAssembly target.
fn zig_target(triple: &str) -> &'static str {
    if triple.contains("wasi") {
        "wasm32-wasi"
    } else {
        "wasm32-freestanding"
    }
}

/// Compile `ir` to a WebAssembly object file with `zig cc` (clang) at `level` (`-O0`): optimized
/// as `opt` + `llc` would be, for the same generic CPU `llc` defaults to. zig reads and writes
/// files only (it takes neither `-x ir` from stdin nor `-o -`), so both go through a directory of
/// their own.
pub(crate) fn compile_with_zig(
    zig: &Path,
    ir: &str,
    target: &Target,
    level: &str,
) -> CodegenResult<Vec<u8>> {
    let dir = ZigDir::new()?;
    let (input, output) = (dir.0.join("unit.ll"), dir.0.join("unit.o"));
    let guarded;
    let ir = match target.threads {
        true => {
            guarded = stack_guard::guarded(ir);
            &guarded
        }
        false => ir,
    };
    std::fs::write(&input, ir).map_err(|e| format!("codegen: cannot write the IR for zig: {e}"))?;
    let mut cmd = Command::new(zig);
    let cpu = match target.threads {
        true => "-mcpu=generic+atomics+bulk_memory",
        false => "-mcpu=generic",
    };
    cmd.args(["cc", "-target", zig_target(&target.triple), cpu])
        // The IR names `wasm32-unknown-unknown`, which zig spells with one more `-unknown`.
        .arg("-Wno-override-module")
        .arg(level)
        .arg("-c")
        .arg(&input)
        .arg("-o")
        .arg(&output);
    run_piped(cmd, b"", "zig cc")?;
    std::fs::read(&output).map_err(|e| format!("codegen: zig cc wrote no object: {e}"))
}

/// A directory of one zig compile's own, removed when dropped: units compile in parallel. It is
/// always a new one: a name already taken (left by a crash, another process with this id, or
/// put there by someone else) is passed over, never written into.
struct ZigDir(PathBuf);

/// The number in the next zig directory's name.
static NEXT_ZIG_DIR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl ZigDir {
    fn new() -> CodegenResult<ZigDir> {
        let temp = std::env::temp_dir();
        for _ in 0..100 {
            let n = NEXT_ZIG_DIR.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = temp.join(format!("velt-wasm-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(ZigDir(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => bail!("codegen: cannot make a directory for zig: {e}"),
            }
        }
        bail!(
            "codegen: cannot make a directory for zig in {}",
            temp.display()
        )
    }
}

impl Drop for ZigDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name already taken is passed over, and what is there is left alone.
    #[test]
    fn zig_directories_are_new() {
        let next = NEXT_ZIG_DIR.load(std::sync::atomic::Ordering::Relaxed);
        let temp = std::env::temp_dir();
        // Only the names this test makes are its own: tests compiling through zig run beside it.
        let taken: Vec<PathBuf> = (next..next + 3)
            .map(|n| temp.join(format!("velt-wasm-{}-{n}", std::process::id())))
            .filter(|dir| std::fs::create_dir(dir).is_ok())
            .collect();
        for dir in &taken {
            std::fs::write(dir.join("theirs"), "x").unwrap();
        }
        let dir = ZigDir::new().unwrap();
        assert!(!taken.contains(&dir.0), "{}", dir.0.display());
        assert!(std::fs::read_dir(&dir.0).unwrap().next().is_none());
        for t in &taken {
            assert!(t.join("theirs").is_file());
            let _ = std::fs::remove_dir_all(t);
        }
    }

    #[test]
    fn version_banner() {
        let rust = "LLVM (http://llvm.org/):\n  LLVM version 22.1.8-rust-1.98.1-stable\n";
        assert_eq!(llvm_major(rust), Some(22));
        assert_eq!(llvm_major("Homebrew LLVM version 19.1.7\n"), Some(19));
        assert_eq!(llvm_major("gcc"), None);
    }
}
