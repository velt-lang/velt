//! A built program holds no folder of the machine that built it (#7636): the files of another package
//! are named by the package, the program's own relative to its root, in both backends and with debug
//! information; two checkouts give one release program. The debug program `velt run` makes names
//! paths that open from the current directory.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

const LEVELS: &str = "export function nth(list: readonly number[], i: i64): number {
  return list[i];
}
export function fail(why: string): number {
  if (why.length > 1) {
    throw new Error(why);
  }
  return why.length;
}
";

const MAIN: &str = r#"import { fail, nth } from "levels";

const at = process.argv.length;
if (at == 3) {
  console.log(nth([1.0, 2.0], at as i64));
}
if (at == 4) {
  throw new Error("own");
}
try {
  fail("caught");
} catch (e) {
  console.log((e as Error).stack);
}
fail("thrown");
"#;

/// The packages `levels` and `app`, which uses it by path, in `dir`; the directory of `app`.
fn checkout(dir: &Path) -> PathBuf {
    let write = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, more: &str| {
        format!("import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n")
    };
    write("levels/package.velt", &manifest("levels", ""));
    write("levels/src/lib.velt", LEVELS);
    let dependencies = ", dependencies: { levels: { path: \"../levels\" } }";
    write("app/package.velt", &manifest("app", dependencies));
    write("app/src/main.velt", MAIN);
    dir.join("app")
}

fn run(program: &Path, args: &[&str], dir: &Path) -> Output {
    let mut cmd = no_window::command(program);
    cmd.args(args).current_dir(dir).env("NO_COLOR", "1");
    cmd.output().expect("run")
}

fn velt(args: &[&str], dir: &Path) -> Output {
    run(Path::new(env!("CARGO_BIN_EXE_velt")), args, dir)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).trim().to_string()
}

/// `app` built with `flags` (no file named, so by its absolute path): the bytes of the program, whose
/// messages have the names of the files.
fn built(app: &Path, flags: &[&str]) -> Vec<u8> {
    let out = app.join(format!("out{}", std::env::consts::EXE_SUFFIX));
    let args = [&["build", "-o", out.to_str().unwrap()], flags].concat();
    let o = velt(&args, app);
    assert!(o.status.success(), "{flags:?}: {}", stderr(&o));
    let o = run(&out, &[], app);
    let said = String::from_utf8_lossy(&o.stdout).replace('\r', "");
    let want = "Uncaught Error: thrown at levels/src/lib.velt:6:5";
    assert_eq!(
        (said.trim(), &*stderr(&o)),
        ("Error: caught", want),
        "{flags:?}"
    );
    let panic =
        "panic: index out of bounds: the len is 2 but the index is 3 at levels/src/lib.velt:2:10";
    assert_eq!(stderr(&run(&out, &["a"], app)), panic, "{flags:?}");
    let own = "Uncaught Error: own at src/main.velt:8:3";
    assert_eq!(stderr(&run(&out, &["a", "b"], app)), own, "{flags:?}");
    std::fs::read(&out).unwrap()
}

/// How often `folder`, by either separator, is in `program`.
fn times(program: &[u8], folder: &str) -> usize {
    let both = [folder.replace('\\', "/"), folder.replace('/', "\\")];
    let count = |text: &String| {
        let text = text.as_bytes();
        program.windows(text.len()).filter(|w| *w == text).count()
    };
    both.iter().map(count).sum()
}

#[test]
fn a_built_program_names_no_folder_of_the_machine() {
    let dir = test_dir::TestDir::new();
    let (one, two) = (dir.path().join("me"), dir.path().join("another/place"));
    let apps = [checkout(&one), checkout(&two)];
    let mut release: Vec<&[&str]> = vec![&["--release", "--backend", "cranelift"]];
    // With debug information, macOS names the object files, where that information is.
    if !cfg!(target_os = "macos") {
        release.push(&["--release", "-g", "--backend", "cranelift"]);
    }
    if velt_codegen_llvm::available() {
        release.push(&["--release"]);
        if !cfg!(target_os = "macos") {
            release.push(&["--release", "-g"]);
        }
    }
    built(&apps[0], &[]);
    for flags in release {
        let [a, b] = [&apps[0], &apps[1]].map(|app| built(app, flags));
        // The name of the test's own directory, whatever way a path to it is written.
        let folder = dir.path().file_name().unwrap().to_str().unwrap();
        assert_eq!(times(&a, folder), 0, "{flags:?}");
        #[cfg(windows)]
        if flags.contains(&"-g") && !flags.contains(&"cranelift") {
            pdb::is_found(&apps[0].join("out.exe"), &a);
        }
        // (A PE file has the time or a hash of its link.)
        if cfg!(target_os = "linux") {
            assert!(a == b, "{flags:?}: two checkouts, two programs");
        }
    }
}

/// So does a WebAssembly module: two checkouts give the same bytes, which name a package's file as the
/// package's.
#[test]
fn a_built_module_names_no_folder_of_the_machine() {
    let (target, runner) = ("wasm32-wasip1", "wasmtime");
    if let Some(missing) = wasm_tools::missing_tools(target, runner) {
        eprintln!("note: {missing} not available; skipping {target}");
        return;
    }
    wasm_tools::build_runtime(&wasm_tools::root(), target);
    let dir = test_dir::TestDir::new();
    let modules = ["me", "another/place"].map(|place| {
        let app = checkout(&dir.path().join(place));
        let flags = ["build", "--release", "--target", target, "-o", "out.wasm"];
        let o = velt(&flags, &app);
        assert!(o.status.success(), "{}", stderr(&o));
        let o = run(Path::new(runner), &["run", "out.wasm"], &app);
        let thrown = "Uncaught Error: thrown at levels/src/lib.velt:6:5";
        assert_eq!(stderr(&o), thrown);
        std::fs::read(app.join("out.wasm")).unwrap()
    });
    let folder = dir.path().file_name().unwrap().to_str().unwrap();
    assert_eq!(times(&modules[0], folder), 0);
    assert_ne!(times(&modules[0], "levels/src/lib.velt"), 0);
    assert!(modules[0] == modules[1], "two checkouts, two modules");
}

#[test]
fn a_program_run_here_names_paths_that_open() {
    let dir = test_dir::TestDir::new();
    let app = checkout(dir.path());
    let thrown = |args: &[&str], from: &Path| {
        let o = velt(args, from);
        stderr(&o).lines().last().unwrap_or_default().to_string()
    };
    let uncaught = "Uncaught Error:";
    assert_eq!(
        thrown(&["run"], &app),
        format!("{uncaught} thrown at ../levels/src/lib.velt:6:5")
    );
    assert_eq!(
        thrown(&["run", "app/src/main.velt"], dir.path()),
        format!("{uncaught} thrown at levels/src/lib.velt:6:5")
    );
    // From another directory it is built again: the paths are others.
    assert_eq!(
        thrown(&["run", "--", "a", "b"], &app.join("src")),
        format!("{uncaught} own at main.velt:8:3")
    );
}

/// The debug information of a program on Windows, in a file beside it.
#[cfg(windows)]
mod pdb {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SymCleanup, SymGetModuleInfoW64, SymInitializeW, SymLoadModuleExW, SymPdb,
        IMAGEHLP_MODULEW64,
    };

    /// `exe`, whose bytes are `program`, names its PDB without a directory, and Windows' symbol
    /// handler, which reads stacks, finds it there.
    pub fn is_found(exe: &Path, program: &[u8]) {
        assert!(
            program.windows(8).any(|w| w == b"out.pdb\0"),
            "no PDB is named"
        );
        let wide: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        // Any number but another user's of the handler stands for a process that isn't running.
        let process = 0x7636 as HANDLE;
        let mut info = IMAGEHLP_MODULEW64 {
            SizeOfStruct: size_of::<IMAGEHLP_MODULEW64>() as u32,
            ..Default::default()
        };
        // SAFETY: the texts end with a zero and, like the structure, outlive the calls; this is the
        // only thread that uses the symbol handler.
        let known = unsafe {
            assert_ne!(
                SymInitializeW(process, std::ptr::null(), 0),
                0,
                "SymInitializeW"
            );
            let base = SymLoadModuleExW(
                process,
                std::ptr::null_mut(),
                wide.as_ptr(),
                std::ptr::null(),
                0x1_4000_0000,
                0,
                std::ptr::null(),
                0,
            );
            assert_ne!(base, 0, "SymLoadModuleExW");
            let known = SymGetModuleInfoW64(process, base, &raw mut info);
            SymCleanup(process);
            known
        };
        assert_ne!(known, 0, "SymGetModuleInfoW64");
        let end = info.LoadedPdbName.iter().position(|c| *c == 0).unwrap_or(0);
        let found = String::from_utf16_lossy(&info.LoadedPdbName[..end]);
        assert_eq!(info.SymType, SymPdb, "found {found:?}");
        assert!(found.ends_with("out.pdb"), "found {found:?}");
    }
}
