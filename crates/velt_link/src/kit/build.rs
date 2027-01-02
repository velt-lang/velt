//! Building a link kit (`velt-kit build`, run when a toolchain is packaged, and by tests): turns
//! the checked-in sources under `crates/velt_link/kit/` into the files of [`super::Kit`]. Needs
//! an `lld` (to write import libraries and stub shared libraries) and, for Windows and glibc
//! kits, a clang or zig (to compile the C startup objects, [`c_compiler`]); a musl kit copies the
//! Rust toolchain's `self-contained` musl files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use object::write::{Object, StandardSection, Symbol, SymbolSection};
use object::{Architecture, BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope};

use super::{
    android, linux_gnu_libs, stamp_text, Arch, KitKind, MACOS_LIBS, MUSL_FILES, STAMP, WINDOWS_LIBS,
};

const CRT_WINDOWS: &str = include_str!("../../kit/crt/windows_x86_64.c");
const CRT_LINUX_GNU: &str = include_str!("../../kit/crt/linux_gnu.c");
const CRT_ANDROID: &str = include_str!("../../kit/crt/android.c");
const LINUX_X86_64: &str = include_str!("../../kit/linux/x86_64.txt");
const LINUX_AARCH64: &str = include_str!("../../kit/linux/aarch64.txt");
const MACOS: &str = include_str!("../../kit/macos.txt");

/// The `.def` file of each [`WINDOWS_LIBS`] entry.
fn windows_def(name: &str) -> Option<&'static str> {
    Some(match name {
        "kernel32" => include_str!("../../kit/windows/kernel32.def"),
        "ntdll" => include_str!("../../kit/windows/ntdll.def"),
        "advapi32" => include_str!("../../kit/windows/advapi32.def"),
        "ws2_32" => include_str!("../../kit/windows/ws2_32.def"),
        "bcrypt" => include_str!("../../kit/windows/bcrypt.def"),
        "userenv" => include_str!("../../kit/windows/userenv.def"),
        "dbghelp" => include_str!("../../kit/windows/dbghelp.def"),
        "secur32" => include_str!("../../kit/windows/secur32.def"),
        "psapi" => include_str!("../../kit/windows/psapi.def"),
        "shell32" => include_str!("../../kit/windows/shell32.def"),
        "user32" => include_str!("../../kit/windows/user32.def"),
        "synchronization" => include_str!("../../kit/windows/synchronization.def"),
        "ucrt" => include_str!("../../kit/windows/ucrt.def"),
        "ole32" => include_str!("../../kit/windows/ole32.def"),
        "oleaut32" => include_str!("../../kit/windows/oleaut32.def"),
        "crypt32" => include_str!("../../kit/windows/crypt32.def"),
        "ncrypt" => include_str!("../../kit/windows/ncrypt.def"),
        "iphlpapi" => include_str!("../../kit/windows/iphlpapi.def"),
        _ => return None,
    })
}

/// What to build.
pub struct Options<'a> {
    /// Target triple of the kit.
    pub target: &'a str,
    /// The kit directory to write (created; files already there are replaced).
    pub out: &'a Path,
    /// The lld to use (any flavor name; it is run with `-flavor`).
    pub lld: &'a Path,
    /// The C compiler of the startup objects (Windows and glibc kits).
    pub cc: CCompiler,
    /// musl and iOS kits: the runtime built for the target (`libvelt_support.a`), copied into the kit, where
    /// `velt` looks for the runtime of a non-host target.
    pub runtime: Option<&'a Path>,
}

/// Build the kit described by `opts`.
pub fn build(opts: &Options) -> Result<(), String> {
    let kind = KitKind::for_target(opts.target)
        .ok_or_else(|| format!("no link kit exists for target `{}`", opts.target))?;
    let arch = Arch::from_triple(opts.target).expect("kit kinds have an arch");
    std::fs::create_dir_all(opts.out)
        .map_err(|e| format!("cannot create {}: {e}", opts.out.display()))?;
    // An interrupted build must not leave a kit that looks complete.
    let _ = std::fs::remove_file(opts.out.join(STAMP));
    match kind {
        KitKind::WindowsMsvc => windows(opts)?,
        KitKind::LinuxGnu => linux_gnu(opts, arch)?,
        KitKind::LinuxMusl => linux_musl(opts, arch)?,
        KitKind::Android => bionic(opts, arch)?,
        KitKind::MacOs => macos(opts)?,
        KitKind::Ios => runtime(opts)?,
    }
    write(&opts.out.join(STAMP), stamp_text(opts.target).as_bytes())
}

fn windows(opts: &Options) -> Result<(), String> {
    let work = opts.out.join("def");
    std::fs::create_dir_all(&work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    for (name, _) in WINDOWS_LIBS {
        let def = work.join(format!("{name}.def"));
        write(
            &def,
            windows_def(name)
                .expect("every kit library has a .def")
                .as_bytes(),
        )?;
        let mut cmd = lld(opts.lld, "link");
        cmd.arg("/lib").arg("/nologo").arg("/machine:x64");
        cmd.arg(arg("/def:", &def));
        cmd.arg(arg("/out:", &opts.out.join(format!("{name}.lib"))));
        run(cmd)?;
    }
    let _ = std::fs::remove_dir_all(&work);
    let triple = "x86_64-pc-windows-msvc";
    let cc = &opts.cc;
    compile_crt(cc, CRT_WINDOWS, triple, &[], &opts.out.join("velt_crt.obj"))?;
    compile_crt(
        cc,
        CRT_WINDOWS,
        triple,
        &["-DVELT_CRT_DLL"],
        &opts.out.join("velt_crt_dll.obj"),
    )
}

fn linux_gnu(opts: &Options, arch: Arch) -> Result<(), String> {
    let list = match arch {
        Arch::X86_64 => LINUX_X86_64,
        Arch::Aarch64 => LINUX_AARCH64,
    };
    stub_libraries(opts, arch, list, &linux_gnu_libs(arch))?;
    compile_crt(
        &opts.cc,
        CRT_LINUX_GNU,
        &format!("{}-unknown-linux-gnu", arch.name()),
        &["-fPIC"],
        &opts.out.join("crt1.o"),
    )
}

/// Android: stubs of bionic, the startup object, and the runtime, compiled for the target where
/// bionic's headers are (mimalloc and the unwinder include them).
fn bionic(opts: &Options, arch: Arch) -> Result<(), String> {
    stub_libraries(
        opts,
        arch,
        &android::list(arch),
        &android::LIBS.map(|(soname, _)| soname),
    )?;
    if let Some(runtime) = opts.runtime {
        copy(runtime, &opts.out.join("libvelt_support.a"))?;
    }
    let triple = format!("{}-linux-android{}", arch.name(), android::API_LEVEL);
    for (name, extra) in [
        ("crt1.o", &["-fPIC"][..]),
        ("crt_shared.o", &["-fPIC", "-DVELT_CRT_SHARED"]),
    ] {
        compile_crt(&opts.cc, CRT_ANDROID, &triple, extra, &opts.out.join(name))?;
    }
    Ok(())
}

/// A stub shared library in the kit for each of `sonames`, with the symbols `list` has of it.
fn stub_libraries(opts: &Options, arch: Arch, list: &str, sonames: &[&str]) -> Result<(), String> {
    let libs = parse_linux_list(list)?;
    let work = opts.out.join("stub-src");
    std::fs::create_dir_all(&work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    for &soname in sonames {
        let symbols = libs
            .get(soname)
            .ok_or_else(|| format!("the {} list has no symbols of {soname}", arch.name()))?;
        let obj = work.join(format!("{soname}.o"));
        write(&obj, &elf_stub_object(arch, symbols)?)?;
        let script = work.join(format!("{soname}.map"));
        write(&script, version_script(symbols).as_bytes())?;
        let mut cmd = lld(opts.lld, "gnu");
        cmd.args(["-shared", "--hash-style=both", "-soname", soname]);
        cmd.arg(arg("--version-script=", &script));
        cmd.arg("-o").arg(opts.out.join(soname)).arg(&obj);
        run(cmd)?;
    }
    let _ = std::fs::remove_dir_all(&work);
    Ok(())
}

fn linux_musl(opts: &Options, arch: Arch) -> Result<(), String> {
    let triple = format!("{}-unknown-linux-musl", arch.name());
    let sysroot = crate::wasm::rust_sysroot().ok_or("cannot run `rustc --print sysroot`")?;
    let dir = sysroot.join(format!("lib/rustlib/{triple}/lib/self-contained"));
    if !dir.is_dir() {
        return Err(format!(
            "{} not found: run `rustup target add {triple}`",
            dir.display()
        ));
    }
    for name in MUSL_FILES {
        copy(&dir.join(name), &opts.out.join(name))?;
    }
    if let Some(runtime) = opts.runtime {
        copy(runtime, &opts.out.join(crate::runtime_lib_name(&triple)))?;
    }
    Ok(())
}

/// An iOS kit: the runtime, which is all of it.
fn runtime(opts: &Options) -> Result<(), String> {
    let runtime = opts
        .runtime
        .ok_or_else(|| format!("`{}` needs its runtime: pass --runtime", opts.target))?;
    copy(
        runtime,
        &opts.out.join(crate::runtime_lib_name(opts.target)),
    )
}

fn macos(opts: &Options) -> Result<(), String> {
    let mut symbols: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (n, line) in MACOS.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (lib, sym) = line
            .split_once(' ')
            .ok_or_else(|| format!("kit/macos.txt:{}: expected `<library> <symbol>`", n + 1))?;
        symbols.entry(lib).or_default().push(sym.trim());
    }
    for (lib, path, install_name) in MACOS_LIBS {
        let syms = symbols.get(lib).map(Vec::as_slice).unwrap_or_default();
        let file = opts.out.join(path);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        write(&file, tbd(install_name, syms).as_bytes())?;
    }
    Ok(())
}

/// A TAPI text stub (`.tbd`, version 4) exporting `symbols` from `install_name`.
pub(crate) fn tbd(install_name: &str, symbols: &[&str]) -> String {
    let quoted: Vec<String> = symbols.iter().map(|s| format!("'{s}'")).collect();
    format!(
        "--- !tapi-tbd\n\
         tbd-version: 4\n\
         targets: [ x86_64-macos, arm64-macos ]\n\
         install-name: '{install_name}'\n\
         current-version: 1\n\
         exports:\n  - targets: [ x86_64-macos, arm64-macos ]\n    symbols: [ {} ]\n...\n",
        quoted.join(", ")
    )
}

/// One symbol of a glibc stub library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StubSymbol {
    pub name: String,
    /// Symbol version (`GLIBC_2.2.5`), `None` for an unversioned symbol.
    pub version: Option<String>,
    /// Data (an object with a size) rather than a function.
    pub data: bool,
    pub size: u64,
}

/// `kit/linux/<arch>.txt`: `<soname> <version|-> <F|O> <size> <name>` per line.
pub(crate) fn parse_linux_list(text: &str) -> Result<BTreeMap<String, Vec<StubSymbol>>, String> {
    let mut libs: BTreeMap<String, Vec<StubSymbol>> = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("kit/linux list line {}: `{line}`", n + 1);
        let f: Vec<&str> = line.split_whitespace().collect();
        let [soname, version, kind, size, name] = f[..] else {
            return Err(bad());
        };
        libs.entry(soname.to_string())
            .or_default()
            .push(StubSymbol {
                name: name.to_string(),
                version: (version != "-").then(|| version.to_string()),
                data: match kind {
                    "F" => false,
                    "O" => true,
                    _ => return Err(bad()),
                },
                size: size.parse().map_err(|_| bad())?,
            });
    }
    Ok(libs)
}

/// A relocatable ELF object defining `symbols` (functions at one `ret`, data objects as zeroes
/// of their size), linked into a stub shared library.
pub(crate) fn elf_stub_object(arch: Arch, symbols: &[StubSymbol]) -> Result<Vec<u8>, String> {
    let (architecture, ret): (_, &[u8]) = match arch {
        Arch::X86_64 => (Architecture::X86_64, &[0xc3]),
        Arch::Aarch64 => (Architecture::Aarch64, &[0xc0, 0x03, 0x5f, 0xd6]),
    };
    let mut obj = Object::new(BinaryFormat::Elf, architecture, Endianness::Little);
    let text = obj.section_id(StandardSection::Text);
    let code = obj.append_section_data(text, ret, 16);
    let data = obj.section_id(StandardSection::Data);
    for s in symbols {
        let (section, value, kind) = if s.data {
            let size = usize::try_from(s.size.max(1)).map_err(|_| "symbol too large")?;
            let offset = obj.append_section_data(data, &vec![0; size], 8);
            (data, offset, SymbolKind::Data)
        } else {
            (text, code, SymbolKind::Text)
        };
        obj.add_symbol(Symbol {
            name: s.name.as_bytes().to_vec(),
            value,
            size: s.size,
            kind,
            scope: SymbolScope::Dynamic,
            weak: false,
            section: SymbolSection::Section(section),
            flags: SymbolFlags::None,
        });
    }
    obj.write()
        .map_err(|e| format!("cannot write a stub object: {e}"))
}

/// An lld version script giving each symbol its version.
pub(crate) fn version_script(symbols: &[StubSymbol]) -> String {
    let mut by_version: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for s in symbols {
        if let Some(v) = &s.version {
            by_version.entry(v).or_default().push(&s.name);
        }
    }
    let mut out = String::new();
    for (version, names) in by_version {
        out.push_str(version);
        out.push_str(" {\n  global:\n");
        for n in names {
            out.push_str(&format!("    {n};\n"));
        }
        out.push_str("};\n");
    }
    out
}

/// Compile the C startup source `source` for `triple` into `out` with the C compiler `cc`
/// ([`c_compiler`]): a freestanding object that includes no header and calls nothing but the C
/// library and the system's DLLs. It keeps its unwind tables (`.pdata`/`.xdata` on Windows,
/// `.eh_frame` on Linux), which `-ffreestanding` would drop: without them Windows unwinds
/// `mainCRTStartup`, which saves registers and moves the stack, as a leaf, so exception dispatch,
/// debuggers and stack walks stop there, and an unwind out of a constructor through the
/// initializer has no frame information. The source is written into a directory of the compile's own,
/// beside `out`, so kit builds started at once from one directory (tests in parallel processes)
/// never share a file (#4243).
fn compile_crt(
    cc: &CCompiler,
    source: &str,
    triple: &str,
    extra: &[&str],
    out: &Path,
) -> Result<(), String> {
    let work = WorkDir::new(out.parent().unwrap_or(Path::new(".")))?;
    let src = work.0.join(format!(
        "{}.c",
        out.file_stem().unwrap_or_default().to_string_lossy()
    ));
    write(&src, source.as_bytes())?;
    let mut cmd = cc.command();
    cmd.arg(format!("--target={triple}"));
    cmd.args([
        "-c",
        "-O2",
        "-ffreestanding",
        "-funwind-tables",
        "-fno-builtin",
        "-fno-stack-protector",
        "-Wall",
        "-Werror",
    ]);
    cmd.args(extra).arg("-o").arg(out).arg(&src);
    run(cmd)?;
    let bytes = std::fs::read(out).map_err(|e| format!("cannot read {}: {e}", out.display()))?;
    match rust_marks(&bytes)?.as_slice() {
        [] => Ok(()),
        marks => Err(format!(
            "{} holds Rust code ({}): the startup objects are C",
            out.display(),
            marks.join(", ")
        )),
    }
}

/// What in the object `bytes` says Rust compiled it: a Rust-mangled symbol (`_R…`, or `_ZN…E`
/// with a hash), or rustc's ident in an ELF `.comment`. A program links the startup objects, and
/// no Rust reaches a program.
pub(crate) fn rust_marks(bytes: &[u8]) -> Result<Vec<String>, String> {
    use object::{Object, ObjectSection, ObjectSymbol};
    let file = object::File::parse(bytes).map_err(|e| format!("not an object: {e}"))?;
    let mut marks: Vec<String> = (file.symbols())
        .filter_map(|s| s.name().ok())
        .filter(|n| n.starts_with("_R") || n.starts_with("__imp__R") || legacy_rust(n))
        .map(|n| format!("symbol `{n}`"))
        .collect();
    if let Some(comment) = file.section_by_name(".comment") {
        let data = comment.data().unwrap_or_default();
        if data.windows(5).any(|w| w == b"rustc") {
            marks.push("rustc in `.comment`".into());
        }
    }
    Ok(marks)
}

/// A Rust symbol of the legacy mangling: `_ZN` … `17h<16 hex digits>E`.
fn legacy_rust(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("_ZN").and_then(|r| r.strip_suffix('E')) else {
        return false;
    };
    rest.len() > 19
        && rest[rest.len() - 19..].starts_with("17h")
        && rest[rest.len() - 16..]
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
}

/// The C compiler that compiles the startup objects: a clang, or a zig (run as `zig clang`),
/// which compiles for every target from any machine.
#[derive(Clone, Debug)]
pub struct CCompiler {
    path: PathBuf,
    zig: bool,
}

impl CCompiler {
    /// `path` (a file named `zig` is run as `zig clang`).
    pub fn at(path: &Path) -> CCompiler {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        CCompiler {
            path: path.to_path_buf(),
            zig: stem == "zig",
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        if self.zig {
            cmd.arg("clang");
        }
        cmd
    }
}

/// The C compiler a kit is built with when none is given: `$VELT_CLANG`, else `$VELT_ZIG`, else
/// `clang` on `PATH` (as the build of a program finds one).
pub fn c_compiler() -> CCompiler {
    match (std::env::var_os("VELT_CLANG"), std::env::var_os("VELT_ZIG")) {
        (Some(clang), _) => CCompiler::at(Path::new(&clang)),
        (None, Some(zig)) => CCompiler::at(Path::new(&zig)),
        (None, None) => CCompiler::at(Path::new("clang")),
    }
}

/// A new directory of one compile's own in `parent`, removed when dropped. A name already taken
/// (another process, a crash) is passed over, never written into.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new(parent: &Path) -> Result<WorkDir, String> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        for _ in 0..100 {
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = parent.join(format!(".velt-crt-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Ok(WorkDir(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("cannot make {}: {e}", dir.display())),
            }
        }
        Err(format!(
            "cannot make a directory for the compiler in {}",
            parent.display()
        ))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `lld -flavor <flavor>`.
fn lld(lld: &Path, flavor: &str) -> Command {
    let mut cmd = Command::new(lld);
    cmd.args(["-flavor", flavor]);
    cmd
}

fn arg(prefix: &str, path: &Path) -> std::ffi::OsString {
    let mut a = std::ffi::OsString::from(prefix);
    a.push(path);
    a
}

fn run(cmd: Command) -> Result<(), String> {
    crate::run_linker(cmd)
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to)
        .map(drop)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))
}

/// The lld a kit is built with when none is given: the bundled one next to this executable,
/// else the Rust toolchain's `rust-lld`.
pub fn default_lld() -> Option<PathBuf> {
    crate::bundled::find_lld()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_lists_parse() {
        let libs = parse_linux_list(
            "# comment\nlibc.so.6 GLIBC_2.2.5 F 0 malloc\nlibc.so.6 GLIBC_2.2.5 O 8 stdout\nlibgcc_s.so.1 - F 0 x\n",
        )
        .unwrap();
        let libc = &libs["libc.so.6"];
        assert_eq!(libc.len(), 2);
        assert!(libc[1].data && libc[1].size == 8);
        assert_eq!(libs["libgcc_s.so.1"][0].version, None);
        assert!(parse_linux_list("libc.so.6 X Q 0 y").is_err());
        assert!(parse_linux_list("too few").is_err());
    }

    #[test]
    fn version_scripts_group_by_version() {
        let s = |name: &str, v: Option<&str>| StubSymbol {
            name: name.into(),
            version: v.map(Into::into),
            data: false,
            size: 0,
        };
        let script = version_script(&[
            s("b", Some("GLIBC_2.3")),
            s("a", Some("GLIBC_2.2.5")),
            s("c", Some("GLIBC_2.2.5")),
            s("u", None),
        ]);
        assert_eq!(
            script,
            "GLIBC_2.2.5 {\n  global:\n    a;\n    c;\n};\nGLIBC_2.3 {\n  global:\n    b;\n};\n"
        );
    }

    #[test]
    fn stub_objects_define_their_symbols() {
        use object::{Object as _, ObjectSymbol};
        let syms = [
            StubSymbol {
                name: "f".into(),
                version: None,
                data: false,
                size: 0,
            },
            StubSymbol {
                name: "d".into(),
                version: None,
                data: true,
                size: 24,
            },
        ];
        let bytes = elf_stub_object(Arch::Aarch64, &syms).unwrap();
        let file = object::File::parse(&*bytes).unwrap();
        let found: Vec<(String, u64)> = file
            .symbols()
            .filter(|s| s.is_global() && !s.is_undefined())
            .map(|s| (s.name().unwrap().to_string(), s.size()))
            .collect();
        assert_eq!(found, vec![("f".into(), 0), ("d".into(), 24)]);
    }

    /// The C compiler of the tests: [`c_compiler`], if it runs.
    fn test_cc() -> Option<CCompiler> {
        let cc = c_compiler();
        let ok = cc
            .command()
            .arg("--version")
            .output()
            .ok()?
            .status
            .success();
        ok.then_some(cc)
    }

    /// Startup objects compiled at once from one working directory (kit builds of tests in
    /// parallel processes) don't remove each other's files (#4243), and leave nothing behind but
    /// their objects.
    #[test]
    fn startup_objects_compile_at_once_from_one_directory() {
        let Some(cc) = test_cc() else {
            eprintln!("note: no clang or zig; skipping");
            return;
        };
        let root = std::env::temp_dir().join(format!("velt-kit-crt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for round in 0..3 {
            let outs: Vec<PathBuf> = (0..8).map(|i| root.join(format!("{round}-{i}"))).collect();
            let failures: Vec<String> = std::thread::scope(|s| {
                let runs: Vec<_> = outs
                    .iter()
                    .map(|dir| {
                        let cc = &cc;
                        s.spawn(move || {
                            std::fs::create_dir_all(dir).unwrap();
                            let triple = "x86_64-unknown-linux-gnu";
                            compile_crt(cc, CRT_LINUX_GNU, triple, &["-fPIC"], &dir.join("crt1.o"))
                        })
                    })
                    .collect();
                runs.into_iter()
                    .filter_map(|r| r.join().unwrap().err())
                    .collect()
            });
            assert!(failures.is_empty(), "round {round}: {failures:?}");
            for dir in &outs {
                let left: Vec<_> = std::fs::read_dir(dir)
                    .unwrap()
                    .map(|e| e.unwrap().file_name())
                    .collect();
                assert_eq!(left, ["crt1.o"], "{}", dir.display());
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every startup object of every kit compiles from C for its target, defines its entry
    /// points, and holds nothing Rust compiled ([`rust_marks`]).
    #[test]
    fn the_startup_objects_are_c_with_entry_points_and_no_rust() {
        let Some(cc) = test_cc() else {
            eprintln!("note: no clang or zig; skipping");
            return;
        };
        use object::{Object, ObjectSection, ObjectSymbol};
        let root = std::env::temp_dir().join(format!("velt-kit-c-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let objects: [(&str, &str, &[&str], &[&str]); 7] = [
            (
                CRT_WINDOWS,
                "x86_64-pc-windows-msvc",
                &[],
                &[
                    "mainCRTStartup",
                    "_tls_used",
                    "__security_check_cookie",
                    "atexit",
                ],
            ),
            (
                CRT_WINDOWS,
                "x86_64-pc-windows-msvc",
                &["-DVELT_CRT_DLL"],
                &[
                    "_DllMainCRTStartup",
                    "_tls_used",
                    "??_7type_info@@6B@",
                    "atexit",
                ],
            ),
            (
                CRT_LINUX_GNU,
                "x86_64-unknown-linux-gnu",
                &["-fPIC"],
                &[
                    "_start",
                    "__dso_handle",
                    "stat64",
                    "atexit",
                    "pthread_atfork",
                ],
            ),
            (
                CRT_LINUX_GNU,
                "aarch64-unknown-linux-gnu",
                &["-fPIC"],
                &["_start", "__dso_handle", "mknod", "atexit"],
            ),
            (
                CRT_ANDROID,
                "x86_64-linux-android29",
                &["-fPIC"],
                &["_start", "__dso_handle", "atexit", "pthread_atfork"],
            ),
            (
                CRT_ANDROID,
                "aarch64-linux-android29",
                &["-fPIC", "-DVELT_CRT_SHARED"],
                &["__dso_handle", "atexit", "pthread_atfork"],
            ),
            (
                CRT_ANDROID,
                "aarch64-linux-android29",
                &["-fPIC"],
                &["_start", "__dso_handle", "atexit", "pthread_atfork"],
            ),
        ];
        for (i, (source, triple, extra, entries)) in objects.into_iter().enumerate() {
            let out = root.join(format!("{i}.o"));
            compile_crt(&cc, source, triple, extra, &out).unwrap_or_else(|e| panic!("{e}"));
            let bytes = std::fs::read(&out).unwrap();
            assert_eq!(rust_marks(&bytes), Ok(vec![]), "{triple} {extra:?}");
            let file = object::File::parse(&*bytes).unwrap();
            let defined: Vec<&str> = (file.symbols())
                .filter(|s| s.is_global() && !s.is_undefined())
                .filter_map(|s| s.name().ok())
                .collect();
            for e in entries {
                assert!(
                    defined.contains(e),
                    "{triple} {extra:?}: no `{e}` in {defined:?}"
                );
            }
            // Unwind tables: a `.pdata` of 12-byte entries on Windows, an `.eh_frame` on Linux.
            let unwind = match file.format() {
                object::BinaryFormat::Coff => ".pdata",
                _ => ".eh_frame",
            };
            let size = file.section_by_name(unwind).map_or(0, |s| s.size());
            assert!(
                size > 0 && (unwind != ".pdata" || size % 12 == 0),
                "{triple} {extra:?}: no unwind tables (`{unwind}` of {size} bytes)"
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An object rustc made is refused: its mangled symbols and its `.comment` say so; an
    /// object of C names alone is not.
    #[test]
    fn a_rust_object_is_refused() {
        let object = |names: &[&str], comment: Option<&[u8]>| {
            let mut obj = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
            let text = obj.section_id(StandardSection::Text);
            let at = obj.append_section_data(text, &[0xc3], 16);
            for name in names {
                obj.add_symbol(Symbol {
                    name: name.as_bytes().to_vec(),
                    value: at,
                    size: 1,
                    kind: SymbolKind::Text,
                    scope: SymbolScope::Linkage,
                    weak: false,
                    section: SymbolSection::Section(text),
                    flags: SymbolFlags::None,
                });
            }
            if let Some(text) = comment {
                let id = obj.add_section(vec![], b".comment".to_vec(), object::SectionKind::Other);
                obj.append_section_data(id, text, 1);
            }
            obj.write().unwrap()
        };
        let rust = object(
            &["_start", "_RNvCs14lOES1vQFS_8velt_crt3run"],
            Some(b"\0rustc version 1.99.0\0"),
        );
        assert_eq!(
            rust_marks(&rust),
            Ok(vec![
                "symbol `_RNvCs14lOES1vQFS_8velt_crt3run`".to_string(),
                "rustc in `.comment`".to_string()
            ])
        );
        let legacy = object(&["_ZN8velt_crt3run17h0123456789abcdefE"], None);
        assert_eq!(rust_marks(&legacy).unwrap().len(), 1);
        let c = object(&["_start", "stat64"], Some(b"\0clang version 21.1.0\0"));
        assert_eq!(rust_marks(&c), Ok(vec![]));
    }

    /// Both manglings of Rust's symbols are marks; C's names, and a C++ name, are not.
    #[test]
    fn rust_symbols_are_told_from_c_ones() {
        assert!(legacy_rust("_ZN8velt_crt3run17h0123456789abcdefE"));
        assert!(!legacy_rust("_ZN3foo3barEv"));
        assert!(!legacy_rust("_start"));
    }

    #[test]
    fn tbd_lists_symbols() {
        let text = tbd("/usr/lib/libSystem.B.dylib", &["_malloc", "_free"]);
        assert!(text.contains("install-name: '/usr/lib/libSystem.B.dylib'"));
        assert!(text.contains("symbols: [ '_malloc', '_free' ]"));
    }
}
