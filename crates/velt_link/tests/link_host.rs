//! Real link on the host: a Cranelift-built object exporting `velt_main` + a stand-in runtime
//! staticlib (compiled here with `rustc`, implementing the few rt_abi.md symbols we call) → exe → run.
//! With the system linker, with the bundled one (the Rust toolchain's `rust-lld` and a kit built
//! here), and with a `$VELT_LINKER` program.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The tests set `$VELT_SUPPORT_LIB`, `$VELT_LINKER` and, for some links, the search path (`$PATH`),
/// which every test reads (`rustc` and `cc` are run from it): one at a time, every one of them.
static ENV: Mutex<()> = Mutex::new(());

use cranelift_codegen::ir::{types, AbiParam, InstBuilder};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};

const STANDIN_RT: &str = r#"
use std::io::Write;
use std::sync::Mutex;

static OUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

extern "C" { fn velt_main() -> i32; }

#[no_mangle]
pub extern "C" fn velt_test_write_i64(_stream: u32, v: i64) {
    write!(OUT.lock().unwrap(), "{v}").unwrap();
}

#[no_mangle]
pub extern "C" fn velt_test_write_byte(_stream: u32, b: u8) {
    OUT.lock().unwrap().push(b);
}

#[no_mangle]
pub extern "C" fn velt_test_flush() {
    let mut buf = OUT.lock().unwrap();
    let mut out = std::io::stdout().lock();
    out.write_all(&buf).unwrap();
    out.flush().unwrap();
    buf.clear();
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let code = unsafe { velt_main() };
    velt_test_flush();
    code
}
"#;

fn host_triple() -> String {
    let arch = std::env::consts::ARCH;
    match std::env::consts::OS {
        "windows" => format!("{arch}-pc-windows-msvc"),
        "macos" => format!("{arch}-apple-darwin"),
        _ if cfg!(target_env = "musl") => format!("{arch}-unknown-linux-musl"),
        _ => format!("{arch}-unknown-linux-gnu"),
    }
}

/// Triple for the hand-built object. Apple's linker rejects Mach-O objects without a platform,
/// and Cranelift only records one for `macosx` triples (`velt_codegen_cl` normalizes the same way).
fn object_triple(triple: &str) -> String {
    match triple.strip_suffix("-apple-darwin") {
        Some("x86_64") => "x86_64-apple-macosx10.12".to_string(),
        Some(arch) => format!("{arch}-apple-macosx11.0"),
        None => triple.to_string(),
    }
}

/// `int32_t velt_main(void) { write_i64(1, 42); write_byte(1, '\n'); flush(); return 7; }`
fn build_object(triple: &str, value: i64) -> Vec<u8> {
    let mut flags = settings::builder();
    flags.set("is_pic", "true").unwrap();
    let isa = cranelift_codegen::isa::lookup_by_name(triple)
        .unwrap()
        .finish(settings::Flags::new(flags))
        .unwrap();
    let builder =
        ObjectBuilder::new(isa, "main", cranelift_module::default_libcall_names()).unwrap();
    let mut module = ObjectModule::new(builder);
    let cc = module.isa().default_call_conv();

    let mut sig_i64 = module.make_signature();
    sig_i64.params.push(AbiParam::new(types::I32));
    sig_i64.params.push(AbiParam::new(types::I64));
    let write_i64 = module
        .declare_function("velt_test_write_i64", Linkage::Import, &sig_i64)
        .unwrap();

    let mut sig_byte = module.make_signature();
    sig_byte.params.push(AbiParam::new(types::I32));
    sig_byte.params.push(AbiParam::new(types::I8).uext());
    let write_byte = module
        .declare_function("velt_test_write_byte", Linkage::Import, &sig_byte)
        .unwrap();

    let sig_flush = module.make_signature();
    let flush = module
        .declare_function("velt_test_flush", Linkage::Import, &sig_flush)
        .unwrap();

    let mut sig_main = module.make_signature();
    sig_main.returns.push(AbiParam::new(types::I32));
    let main = module
        .declare_function("velt_main", Linkage::Export, &sig_main)
        .unwrap();

    let mut ctx = module.make_context();
    ctx.func.signature = sig_main;
    ctx.func.signature.call_conv = cc;
    let mut fctx = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
        let block = b.create_block();
        b.switch_to_block(block);
        b.seal_block(block);
        let fi = module.declare_func_in_func(write_i64, b.func);
        let fb = module.declare_func_in_func(write_byte, b.func);
        let ff = module.declare_func_in_func(flush, b.func);
        let one = b.ins().iconst(types::I32, 1);
        let v = b.ins().iconst(types::I64, value);
        b.ins().call(fi, &[one, v]);
        let nl = b.ins().iconst(types::I8, 10);
        b.ins().call(fb, &[one, nl]);
        b.ins().call(ff, &[]);
        let seven = b.ins().iconst(types::I32, 7);
        b.ins().return_(&[seven]);
        b.finalize();
    }
    module.define_function(main, &mut ctx).unwrap();
    module.finish().emit().unwrap()
}

fn build_standin_rt(dir: &Path, triple: &str) -> PathBuf {
    let src = dir.join("standin_rt.rs");
    std::fs::write(&src, STANDIN_RT).unwrap();
    let out = dir.join(velt_link::runtime_lib_name(triple));
    let st = command(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "staticlib",
            "--crate-name",
            "support_stub",
            "-O",
            "-o",
        ])
        .arg(&out)
        .arg(&src)
        .status()
        .expect("run rustc");
    assert!(st.success(), "rustc failed to build the stand-in runtime");
    out
}

/// A scratch directory with the stand-in runtime and the program object.
struct Setup {
    triple: String,
    dir: PathBuf,
    rt: PathBuf,
    obj: PathBuf,
}

impl Setup {
    fn new(name: &str) -> Setup {
        let triple = host_triple();
        let dir = std::env::temp_dir().join(format!("velt_link_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rt = build_standin_rt(&dir, &triple);
        let obj_ext = if cfg!(windows) { "obj" } else { "o" };
        let obj = dir.join(format!("main.{obj_ext}"));
        std::fs::write(&obj, build_object(&object_triple(&triple), 42)).unwrap();
        Setup {
            triple,
            dir,
            rt,
            obj,
        }
    }

    fn request<'a>(
        &'a self,
        objects: &'a [PathBuf],
        exe: &'a Path,
        release: bool,
    ) -> velt_link::LinkRequest<'a> {
        velt_link::LinkRequest {
            target: &self.triple,
            objects,
            runtime_lib: &self.rt,
            output: exe,
            release,
            native: &[],
            c_libs: rust_std_libs(),
        }
    }
}

/// What the stand-in archive's Rust std calls besides the libraries every program links.
fn rust_std_libs() -> &'static [String] {
    static LIBS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIBS.get_or_init(|| match cfg!(windows) {
        true => vec!["userenv.lib".into(), "dbghelp.lib".into()],
        false => vec![],
    })
}

fn assert_runs(exe: &Path) {
    let o = command(exe).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "42\n",
        "{}",
        exe.display()
    );
    assert_eq!(o.status.code(), Some(7));
}

#[test]
fn link_and_run_on_host() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let Setup {
        triple,
        dir,
        rt,
        obj,
    } = Setup::new("host");
    std::env::set_var("VELT_LINKER", "system");
    // $VELT_SUPPORT_LIB is the first place find_runtime_lib looks.
    std::env::set_var("VELT_SUPPORT_LIB", &rt);
    let found = velt_link::find_runtime_lib(&triple).unwrap();
    std::env::remove_var("VELT_SUPPORT_LIB");
    assert_eq!(found, rt);

    for release in [false, true] {
        let exe = dir.join(format!("prog_{release}{}", std::env::consts::EXE_SUFFIX));
        let objects = [obj.clone()];
        velt_link::link(&velt_link::LinkRequest {
            target: &triple,
            objects: &objects,
            runtime_lib: &found,
            output: &exe,
            release,
            native: &[],
            c_libs: rust_std_libs(),
        })
        .unwrap_or_else(|e| panic!("link failed (release={release}):\n{e}"));
        assert_runs(&exe);
    }

    // A missing symbol must surface the linker's own error text. Of code the program reaches: the
    // link drops the rest.
    let bad_rt_src = dir.join("empty_rt.rs");
    std::fs::write(
        &bad_rt_src,
        "extern \"C\" { fn velt_main() -> i32; }\n\
         #[no_mangle] pub extern \"C\" fn main() -> i32 { unsafe { velt_main() } }",
    )
    .unwrap();
    let bad_rt = dir.join(format!("bad_{}", velt_link::runtime_lib_name(&triple)));
    let st = command("rustc")
        .args(["--crate-type", "staticlib", "--crate-name", "bad", "-o"])
        .arg(&bad_rt)
        .arg(&bad_rt_src)
        .status()
        .unwrap();
    assert!(st.success());
    let objects = [obj.clone()];
    let err = velt_link::link(&velt_link::LinkRequest {
        target: &triple,
        objects: &objects,
        runtime_lib: &bad_rt,
        output: &dir.join(format!("bad{}", std::env::consts::EXE_SUFFIX)),
        release: false,
        native: &[],
        c_libs: rust_std_libs(),
    })
    .unwrap_err();
    assert!(
        err.contains("velt_test_write_i64"),
        "linker error should name the missing symbol:\n{err}"
    );
    std::env::remove_var("VELT_LINKER");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The first program named `name` on the search path `path`.
#[cfg(target_os = "linux")]
fn on_path(path: &std::ffi::OsStr, name: &str) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Linux with lld under a versioned name alone on `PATH` (`ld.lld-18` and no `ld.lld`, as
/// Debian's and Ubuntu's `lld-18` package and GitHub's Ubuntu runners have it): the system link
/// runs that lld, where it ran GNU ld (several times slower on the static runtime). The search
/// path here holds `cc` and a versioned lld that notes it ran; skipped where the machine has no
/// lld at all.
#[cfg(target_os = "linux")]
#[test]
fn a_versioned_lld_alone_links_on_linux() {
    use std::os::unix::fs::PermissionsExt;
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let setup = Setup::new("versioned-lld");
    let path = std::env::var_os("PATH").unwrap();
    let lld = on_path(&path, "ld.lld").or_else(|| {
        (11..=40)
            .rev()
            .find_map(|v| on_path(&path, &format!("ld.lld-{v}")))
    });
    let (Some(lld), Some(cc)) = (lld, on_path(&path, "cc")) else {
        eprintln!("note: no lld or no cc on PATH; skipping");
        let _ = std::fs::remove_dir_all(&setup.dir);
        return;
    };
    // The only directory on the search path: `cc`, and lld as `ld.lld-18`, which notes that it
    // ran and runs the real one.
    let bin = setup.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(&cc, bin.join("cc")).unwrap();
    let ran = setup.dir.join("lld-ran");
    let versioned = bin.join("ld.lld-18");
    let script = format!(
        "#!/bin/sh\n: > '{}'\nexec '{}' \"$@\"\n",
        ran.display(),
        lld.display()
    );
    std::fs::write(&versioned, script).unwrap();
    std::fs::set_permissions(&versioned, std::fs::Permissions::from_mode(0o755)).unwrap();
    let objects = [setup.obj.clone()];
    let temp_before = velt_ld_dirs();
    std::env::set_var("VELT_LINKER", "system");
    std::env::set_var("PATH", &bin);
    let mut results = vec![];
    for release in [false, true] {
        let exe = setup.dir.join(format!("versioned_{release}"));
        let _ = std::fs::remove_file(&ran);
        let linked = velt_link::link(&setup.request(&objects, &exe, release));
        results.push((release, exe, linked, ran.is_file()));
    }
    std::env::set_var("PATH", &path);
    std::env::remove_var("VELT_LINKER");
    for (release, exe, linked, lld_ran) in results {
        linked.unwrap_or_else(|e| panic!("link failed (release={release}):\n{e}"));
        assert!(lld_ran, "the versioned lld did not run (release={release})");
        assert_runs(&exe);
    }
    // The directory each link made for the name `ld.lld` is gone.
    assert_eq!(velt_ld_dirs(), temp_before);
    let _ = std::fs::remove_dir_all(&setup.dir);
}

/// The directories this process's links made in the temporary directory and left there.
#[cfg(target_os = "linux")]
fn velt_ld_dirs() -> Vec<PathBuf> {
    let mine = format!("velt-ld-{}-", std::process::id());
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&mine))
        })
        .collect();
    dirs.sort();
    dirs
}

/// Whether the executable at `exe` has a Rich header: `link.exe` writes one between the DOS stub
/// and the PE header of everything it links, and lld-link never does.
#[cfg(windows)]
fn has_rich_header(exe: &Path) -> bool {
    let bytes = std::fs::read(exe).unwrap();
    let pe = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
    let stub = &bytes[0x40..pe.min(bytes.len())];
    stub.windows(4).any(|w| w == b"Rich")
}

/// Windows with `lld-link.exe` on `PATH`: the system link runs it (the output has no Rich
/// header, which `link.exe` always writes), in debug and `--release`, and the programs run.
/// With an `lld-link.exe` that fails, the link is done by `link.exe` (a Rich header). The
/// search path here holds only the directory of the lld-link under test (LLVM's `bin`, or the
/// stand-in's); `link.exe` is found
/// through the registry. Skipped on a machine without lld-link.
#[cfg(windows)]
#[test]
fn lld_link_on_the_path_links_on_windows() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let setup = Setup::new("lld-link");
    let path = std::env::var_os("PATH").unwrap();
    let lld = std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| d.join("lld-link.exe"))
        .find(|p| p.is_file());
    let Some(lld) = lld else {
        eprintln!("note: no lld-link.exe on PATH; skipping");
        let _ = std::fs::remove_dir_all(&setup.dir);
        return;
    };
    // The real one, in the directory it is installed in (it may need what is beside it); and
    // a stand-in that fails, alone in a directory (built here, while `rustc` is still on the
    // search path).
    let real = lld.parent().unwrap().to_path_buf();
    let failing = setup.dir.join("failing");
    std::fs::create_dir_all(&failing).unwrap();
    let stub = setup.dir.join("stub.rs");
    std::fs::write(&stub, "fn main() { std::process::exit(1); }").unwrap();
    let built = command("rustc")
        .args(["--crate-name", "stub", "-o"])
        .arg(failing.join("lld-link.exe"))
        .arg(&stub)
        .status()
        .unwrap();
    assert!(built.success(), "the failing stand-in did not build");

    let objects = [setup.obj.clone()];
    std::env::set_var("VELT_LINKER", "system");
    let mut results = vec![];
    for (dir, name) in [(&real, "lld"), (&failing, "fallback")] {
        std::env::set_var("PATH", dir);
        for release in [false, true] {
            let exe = setup.dir.join(format!("{name}_{release}.exe"));
            let linked = velt_link::link(&setup.request(&objects, &exe, release));
            results.push((name, release, exe, linked));
        }
    }
    std::env::set_var("PATH", &path);
    std::env::remove_var("VELT_LINKER");
    for (name, release, exe, linked) in results {
        linked.unwrap_or_else(|e| panic!("{name} link failed (release={release}):\n{e}"));
        assert_runs(&exe);
        // lld-link's output has no Rich header; the fallback's, `link.exe`'s, has one.
        assert_eq!(
            has_rich_header(&exe),
            name == "fallback",
            "{name} (release={release}): {}",
            exe.display()
        );
    }
    let _ = std::fs::remove_dir_all(&setup.dir);
}

/// macOS: the system link asks the compiler driver once what `ld` command it runs and then runs
/// `ld` itself (`macos_ld.rs`). With a `cc` first on the search path that notes each run and
/// then is the real driver, and a home directory of the test's own (where the answer is kept):
/// the first link runs the driver once, to ask (`-###`); the next links, debug and `--release`,
/// run it not at all; and every program runs.
#[cfg(target_os = "macos")]
#[test]
fn macos_links_with_ld_itself_after_asking_the_driver_once() {
    use std::os::unix::fs::PermissionsExt;
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let setup = Setup::new("macos-ld");
    let bin = setup.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let runs = setup.dir.join("cc-runs");
    let shim = bin.join("cc");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\nexec /usr/bin/cc \"$@\"\n",
        runs.display()
    );
    std::fs::write(&shim, script).unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    let home = setup.dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let (old_path, old_home) = (std::env::var_os("PATH").unwrap(), std::env::var_os("HOME"));
    let mut path = vec![bin.clone()];
    path.extend(std::env::split_paths(&old_path));
    std::env::set_var("PATH", std::env::join_paths(path).unwrap());
    std::env::set_var("HOME", &home);
    std::env::set_var("VELT_LINKER", "system");
    let objects = [setup.obj.clone()];
    let mut results = vec![];
    for (n, release) in [false, true, false].into_iter().enumerate() {
        let exe = setup.dir.join(format!("direct_{n}"));
        let linked = velt_link::link(&setup.request(&objects, &exe, release));
        let ran = std::fs::read_to_string(&runs).unwrap_or_default();
        results.push((exe, linked, ran));
    }
    std::env::set_var("PATH", &old_path);
    match old_home {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
    std::env::remove_var("VELT_LINKER");
    for (exe, linked, _) in &results {
        linked
            .as_ref()
            .unwrap_or_else(|e| panic!("link failed:\n{e}"));
        assert_runs(exe);
    }
    // One run of the driver in all, the question, before the first link.
    for (_, _, ran) in &results {
        let lines: Vec<&str> = ran.lines().collect();
        assert_eq!(lines.len(), 1, "the driver ran: {lines:?}");
        assert!(lines[0].starts_with("-### "), "{lines:?}");
    }
    let kept = home.join("Library/Caches/velt/ld");
    assert_eq!(
        std::fs::read_dir(&kept).unwrap().count(),
        1,
        "{}",
        kept.display()
    );
    let _ = std::fs::remove_dir_all(&setup.dir);
}

/// macOS: a direct link that fails goes through the driver, and what was kept for it is
/// forgotten. After a first link has asked the driver, the kept answer is made to name an `ld`
/// that fails (with that program's size and time, as a toolchain whose SDK moved would still
/// have): the next link succeeds, through `cc`; the kept file is gone; and the link after it
/// asks the driver again and runs `ld` itself.
#[cfg(target_os = "macos")]
#[test]
fn a_failed_direct_link_on_macos_goes_through_cc_and_is_forgotten() {
    use std::os::unix::fs::PermissionsExt;
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let setup = Setup::new("macos-ld-fails");
    let bin = setup.dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let runs = setup.dir.join("cc-runs");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\nexec /usr/bin/cc \"$@\"\n",
        runs.display()
    );
    std::fs::write(bin.join("cc"), script).unwrap();
    // A stand-in `ld` that links nothing.
    let failing = setup.dir.join("failing").join("ld");
    std::fs::create_dir_all(failing.parent().unwrap()).unwrap();
    std::fs::write(&failing, "#!/bin/sh\nexit 1\n").unwrap();
    for program in [bin.join("cc"), failing.clone()] {
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let home = setup.dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let kept = home.join("Library/Caches/velt/ld");
    let kept_files = || -> Vec<PathBuf> {
        std::fs::read_dir(&kept)
            .map(|d| d.map(|e| e.unwrap().path()).collect())
            .unwrap_or_default()
    };
    let (old_path, old_home) = (std::env::var_os("PATH").unwrap(), std::env::var_os("HOME"));
    let mut path = vec![bin.clone()];
    path.extend(std::env::split_paths(&old_path));
    std::env::set_var("PATH", std::env::join_paths(path).unwrap());
    std::env::set_var("HOME", &home);
    std::env::set_var("VELT_LINKER", "system");
    let objects = [setup.obj.clone()];
    let exe = |n: u32| setup.dir.join(format!("fallback_{n}"));
    let driver_runs = || -> Vec<String> {
        let text = std::fs::read_to_string(&runs).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    };

    let first = velt_link::link(&setup.request(&objects, &exe(1), false));
    let after_first = (driver_runs(), kept_files());
    // The kept answer now names the failing `ld`, with its size and time.
    let mut rewritten = false;
    if let [file] = after_first.1.as_slice() {
        let m = std::fs::metadata(&failing).unwrap();
        let nanos = (m.modified().unwrap())
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let text = std::fs::read_to_string(file).unwrap();
        let lines: Vec<String> = (text.lines())
            .map(|l| {
                if l.starts_with("ld ") {
                    format!("ld {} {nanos}", m.len())
                } else if l.starts_with("program ") {
                    format!("program {}", failing.display())
                } else {
                    l.to_string()
                }
            })
            .collect();
        std::fs::write(file, lines.join("\n") + "\n").unwrap();
        rewritten = true;
    }
    let second = velt_link::link(&setup.request(&objects, &exe(2), false));
    let after_second = (driver_runs(), kept_files());
    let third = velt_link::link(&setup.request(&objects, &exe(3), false));
    let after_third = (driver_runs(), kept_files());

    std::env::set_var("PATH", &old_path);
    match old_home {
        Some(h) => std::env::set_var("HOME", h),
        None => std::env::remove_var("HOME"),
    }
    std::env::remove_var("VELT_LINKER");

    for (n, linked) in [(1, first), (2, second), (3, third)] {
        linked.unwrap_or_else(|e| panic!("link {n} failed:\n{e}"));
        assert_runs(&exe(n));
    }
    let asks = |runs: &[String]| runs.iter().filter(|l| l.starts_with("-### ")).count();
    // The first link asked the driver and kept its answer.
    assert_eq!(
        (after_first.0.len(), asks(&after_first.0)),
        (1, 1),
        "{:?}",
        after_first.0
    );
    assert!(rewritten, "one kept file: {:?}", after_first.1);
    // The second ran the failing `ld`, then the driver as the linker, and forgot the answer.
    assert_eq!(
        (after_second.0.len(), asks(&after_second.0)),
        (2, 1),
        "{:?}",
        after_second.0
    );
    assert!(after_second.1.is_empty(), "{:?}", after_second.1);
    // The third asked again and linked with `ld` itself.
    assert_eq!(
        (after_third.0.len(), asks(&after_third.0)),
        (3, 2),
        "{:?}",
        after_third.0
    );
    assert_eq!(after_third.1.len(), 1);
    let _ = std::fs::remove_dir_all(&setup.dir);
}

/// The bundled linker: a kit for the host built here, linked with the Rust toolchain's
/// `rust-lld` (what `velt` falls back to in a checkout).
#[test]
fn bundled_linker_links_and_runs() {
    // It sets nothing, but runs `rustc` from the search path, which another test changes.
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let setup = Setup::new("bundled");
    let Some(lld) = velt_link::bundled::find_lld() else {
        eprintln!("skipped: no rust-lld");
        return;
    };
    let kit_dir = setup.dir.join("kit");
    velt_link::kit::build::build(&velt_link::kit::build::Options {
        target: &setup.triple,
        out: &kit_dir,
        lld: &lld,
        cc: velt_link::kit::build::c_compiler(),
        runtime: None,
    })
    .unwrap_or_else(|e| panic!("kit build failed:\n{e}"));
    let bundled = velt_link::bundled::Bundled {
        lld,
        kit: velt_link::kit::Kit::open(&kit_dir, &setup.triple).unwrap(),
    };
    let objects = [setup.obj.clone()];
    for release in [false, true] {
        let exe = setup
            .dir
            .join(format!("bundled_{release}{}", std::env::consts::EXE_SUFFIX));
        velt_link::link_bundled(&setup.request(&objects, &exe, release), &bundled)
            .unwrap_or_else(|e| panic!("bundled link failed (release={release}):\n{e}"));
        assert_runs(&exe);
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            use object::Object;
            let build_id = |path: &Path| {
                let bytes = std::fs::read(path).unwrap();
                let elf = object::File::parse(&*bytes).unwrap();
                elf.build_id().unwrap().unwrap().to_vec()
            };
            let id = build_id(&exe);
            assert_eq!(id.len(), if release { 20 } else { 8 });
            if !release {
                let other = setup.dir.join("other.o");
                std::fs::write(&other, build_object(&setup.triple, 43)).unwrap();
                let out = setup.dir.join("other");
                velt_link::link_bundled(&setup.request(&[other], &out, false), &bundled).unwrap();
                assert_ne!(id, build_id(&out));
            }
        }
    }
    #[cfg(unix)]
    links_a_library_the_kit_has_not(&setup, &bundled);
    let _ = std::fs::remove_dir_all(&setup.dir);
}

/// A system library that is not the platform's own (`links: ["z"]`), which no kit has, is found in
/// `$LIBRARY_PATH` as `cc` finds it (#5793): one built here, as no machine is sure to have another.
#[cfg(unix)]
fn links_a_library_the_kit_has_not(setup: &Setup, bundled: &velt_link::bundled::Bundled) {
    let dir = setup.dir.join("hostlib");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("h.c"), "int velt_host_lib(void) { return 1; }\n").unwrap();
    let (kind, ext) = match cfg!(target_os = "macos") {
        true => ("-dynamiclib", "dylib"),
        false => ("-shared", "so"),
    };
    let made = std::process::Command::new("cc")
        .args([kind, "-fPIC", "h.c", "-o"])
        .arg(dir.join(format!("libvelthostlib.{ext}")))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let objects = [setup.obj.clone()];
    let c_libs = ["-lvelthostlib".to_string()];
    let exe = setup.dir.join("bundled_hostlib");
    let request = velt_link::LinkRequest {
        c_libs: &c_libs,
        ..setup.request(&objects, &exe, false)
    };
    let error = velt_link::link_bundled(&request, bundled).unwrap_err();
    assert!(error.contains("-lvelthostlib"), "{error}");
    let before = std::env::var_os("LIBRARY_PATH");
    std::env::set_var("LIBRARY_PATH", &dir);
    let linked = velt_link::link_bundled(&request, bundled);
    match before {
        Some(v) => std::env::set_var("LIBRARY_PATH", v),
        None => std::env::remove_var("LIBRARY_PATH"),
    }
    linked.unwrap_or_else(|e| panic!("no library of $LIBRARY_PATH:\n{e}"));
    assert_runs(&exe);
    #[cfg(target_os = "macos")]
    links_from_the_sdk(setup, bundled);
}

/// A library and a framework of the macOS SDK that the kit has no stub for, one of which
/// re-exports others (Foundation: CoreFoundation and libobjc). SDKs since macOS 27's name targets
/// in their stubs that lld doesn't know (`macos_sdk`).
#[cfg(target_os = "macos")]
fn links_from_the_sdk(setup: &Setup, bundled: &velt_link::bundled::Bundled) {
    let objects = [setup.obj.clone()];
    let c_libs = ["-lz", "-framework", "Foundation"].map(String::from);
    let exe = setup.dir.join("bundled_sdk");
    let request = velt_link::LinkRequest {
        c_libs: &c_libs,
        ..setup.request(&objects, &exe, false)
    };
    velt_link::link_bundled(&request, bundled)
        .unwrap_or_else(|e| panic!("no library of the SDK:\n{e}"));
    assert_runs(&exe);
    assert!(!setup.dir.join("bundled_sdk.sdk").exists(), "stubs left");
}

/// `$VELT_LINKER=<program>` runs that program with the system linker's arguments.
#[test]
fn velt_linker_names_the_linker_program() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let setup = Setup::new("override");
    let log = setup.dir.join("args.txt");
    // A wrapper that records its arguments, then links with the system linker (`cc`) on Unix;
    // on Windows it only records them (link.exe needs the environment velt finds for it).
    let wrapper = if cfg!(windows) {
        let w = setup.dir.join("linker.cmd");
        std::fs::write(
            &w,
            format!("@echo %* > \"{}\"\r\n@exit /b 1\r\n", log.display()),
        )
        .unwrap();
        w
    } else {
        let w = setup.dir.join("linker.sh");
        std::fs::write(
            &w,
            format!(
                "#!/bin/sh\necho \"$@\" > '{}'\nexec cc \"$@\"\n",
                log.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&w, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        w
    };
    std::env::set_var("VELT_LINKER", &wrapper);
    let objects = [setup.obj.clone()];
    let exe = setup
        .dir
        .join(format!("override{}", std::env::consts::EXE_SUFFIX));
    let result = velt_link::link(&setup.request(&objects, &exe, false));
    let found = velt_link::find_linker(&setup.triple);
    std::env::remove_var("VELT_LINKER");
    assert_eq!(found.unwrap(), wrapper);
    let args = std::fs::read_to_string(&log).expect("the $VELT_LINKER program ran");
    if cfg!(windows) {
        assert!(args.contains("/OUT:"), "{args}");
        assert!(result.unwrap_err().contains("linker.cmd"));
    } else {
        assert!(args.contains("-o"), "{args}");
        result.unwrap_or_else(|e| panic!("link through the wrapper failed:\n{e}"));
        assert_runs(&exe);
    }
    let _ = std::fs::remove_dir_all(&setup.dir);
}

#[path = "../../../tests/common/command.rs"]
mod command;
use command::command;
