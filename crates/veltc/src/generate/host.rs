//! The generator host: the program that runs the generators a build needs (std's
//! `velt/generate` `serve` loop over them), built by the same compiler.
//!
//! It is built once into an executable in the build cache (`generate-host/<key>/host`, with its
//! own build stamp, so a host whose generators did not change is neither compiled nor linked
//! again) and run as a child process: a crash, an uncaught `throw` or `process.exit` in a
//! generator ends the host, not the compiler. Without a build cache, or with one that can't be
//! written, it is JIT-compiled and run by `velt __generate-host`, as `velt dev --host` runs a program.

use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::commands::{argv_env, ARGV_VAR, SCRIPT_VAR};
use crate::driver::{self, stamp, Artifact, BuildError, BuildOptions, Session};

use super::{guard, process, HOST_COMMAND};

/// The host program's source, for [`host_main`].
const ROOT_SOURCE_ENV: &str = "VELT_GENERATE_ROOT_SOURCE";

/// Where [`host_main`] writes what its build read ([`stamp::inputs_text`]).
const INPUTS_ENV: &str = "VELT_GENERATE_INPUTS";

/// The file beside a cached host that holds its source.
pub(super) const SOURCE: &str = "host.source";

/// A host ready to run: its command, and the files its build read as build-stamp entries
/// (`file <hash> <size> <time>\t<path>`, and `dir`/`probe`/`real` for what resolving its
/// imports looked at), which the output cache and the program's own stamp
/// check (a changed generator changes the output).
pub(super) struct Host {
    command: Command,
    files: Vec<String>,
    /// The JIT host's: where it writes what its build read, which become `files` once it ran.
    inputs: Option<InputsFile>,
    /// Held while the host may run (shared): see [`executable`].
    _lock: Option<std::fs::File>,
}

/// The toolchain's host did not run in this process: the rest of its builds don't try it again.
static SHIPPED_FAILED: AtomicBool = AtomicBool::new(false);

/// Runs the host for the generators `src` imports on `input` ([`Host::run`]). `root`: its virtual
/// path, which their relative imports resolve from; `serves`: their modules and functions, for
/// std's; `verbose`: say when the toolchain's host did not run. `Err`: the host does not build,
/// with its diagnostics as text, or fails.
///
/// The toolchain's host of std's generators ([`super::shipped`]) runs while the build cache has
/// none of its own. One that fails may be one this machine can't start (a mount without execute
/// rights, another C library, a scanner that stops it), which looks like any other exit once the
/// system's loader ran, so the program's own is built and has the last word.
pub(super) fn run(
    root: &Path,
    src: &str,
    serves: &[(String, String)],
    packages: Option<&vpm::PackageGraph>,
    (input, verbose): (&str, bool),
) -> Result<(Vec<u8>, Vec<String>), process::RunError> {
    crate::dev::ahead::refuse("run a generator").map_err(process::RunError::Failed)?;
    // The host of std's generators, which import std alone, serves every project of the build cache:
    // built with one's packages, it would be out of date once that one's `package.velt` is edited.
    let of_std = velt_loader::std_root().is_some_and(|std| root.parent() == Some(&std));
    let packages = packages.filter(|_| !of_std);
    let own = SHIPPED_FAILED.load(Ordering::Relaxed)
        || home(root, src).is_some_and(|h| h.join(super::shipped::EXE).is_file());
    let shipped = (!own).then(|| super::shipped::find(root, serves)).flatten();
    if let Some((exe, files)) = shipped {
        let mut command = Command::new(&exe);
        command.env_remove(ARGV_VAR).env_remove(SCRIPT_VAR);
        let host = Host {
            command,
            files,
            inputs: None,
            _lock: None,
        };
        match host.run(input) {
            Err(process::RunError::Failed(why)) => {
                SHIPPED_FAILED.store(true, Ordering::Relaxed);
                if verbose {
                    eprintln!(
                        "velt: the toolchain's generator host did not run, building one: {}: {}",
                        exe.display(),
                        why.trim_end()
                    );
                }
            }
            ran => return ran,
        }
    } else if verbose && !own && super::shipped::carried() {
        eprintln!("velt: the toolchain's generator host doesn't serve this program, building one");
    }
    let host = prepare(root, src, packages).map_err(process::RunError::Failed)?;
    host.run(input)
}

/// The host built for `src` ([`run`]).
fn prepare(root: &Path, src: &str, packages: Option<&vpm::PackageGraph>) -> Result<Host, String> {
    match executable(root, src, packages) {
        Some(built) => built,
        None => by_jit(root, src),
    }
}

/// The host that `velt __generate-host` compiles and runs, which no linker makes.
fn by_jit(root: &Path, src: &str) -> Result<Host, String> {
    let inputs = InputsFile::new();
    let mut command = jit_command(root, src)?;
    command.env(INPUTS_ENV, &inputs.0);
    Ok(Host {
        command,
        files: vec![],
        inputs: Some(inputs),
        _lock: None,
    })
}

/// [`run`] of a host of std's own, `serves`, which a machine that can't link or start one has by the JIT.
pub(super) fn run_anyhow(
    root: &Path,
    src: &str,
    serves: &[(String, String)],
    input: &str,
) -> Result<(Vec<u8>, Vec<String>), process::RunError> {
    match run(root, src, serves, None, (input, false)) {
        Err(process::RunError::Failed(why)) => {
            let host = by_jit(root, src).map_err(process::RunError::Failed)?;
            host.run(input).map_err(|_| process::RunError::Failed(why))
        }
        ran => ran,
    }
}

/// The cached executable host: `None` without a build cache, and with one nothing can be written to
/// (a read-only disk) that has no such host yet.
fn executable(
    root: &Path,
    src: &str,
    packages: Option<&vpm::PackageGraph>,
) -> Option<Result<Host, String>> {
    let home = home(root, src)?;
    let root = vpm::relpath::absolute(root);
    let root = root.as_path();
    let exe = home.join(super::shipped::EXE);
    // Builds of the same host (two `velt` processes) take turns; a host runs under a shared
    // lock, so it is never rebuilt while it runs.
    let _ = std::fs::create_dir_all(&home);
    let lock = std::fs::File::create(home.join(velt_build_cache::HOST_LOCK)).ok();
    if lock.is_none() && !exe.is_file() {
        return None;
    }
    if let Some(l) = &lock {
        let _ = l.lock();
        // Used now, for the cache's collection.
        let _ = l.set_modified(std::time::SystemTime::now());
    }
    // Its source, for `velt cache generator-host` ([`super::shipped::ship`]).
    if std::fs::read_to_string(home.join(SOURCE)).ok().as_deref() != Some(src) {
        let _ = std::fs::write(home.join(SOURCE), src);
    }
    let opts = BuildOptions {
        input: root.to_path_buf(),
        root_source: Some(src.to_string()),
        output: Some(exe.clone()),
        packages: packages.cloned(),
        ..BuildOptions::default()
    };
    let mut sess = Session::new();
    sess.generator_build = true;
    let before = velt_build_cache::Cache::host_bytes(&home);
    let built = stamp::required(|| driver::rounds_apart(|| driver::build(&mut sess, &opts)));
    if let Some(cache) = crate::build_cache::cache() {
        cache.host_built(&home, before);
    }
    let exe = match built {
        Ok(Artifact::Executable(p)) => p,
        Ok(_) => return Some(Err("the generator host is not an executable".into())),
        Err(e) => return Some(Err(report(&sess, &e))),
    };
    // What the host's build read, from its stamp (also when the stamp made the build a no-op):
    // the files, and what resolving the generators' imports looked at, so a generator module
    // that now resolves to another file (`./gen` to a new `gen.velt` over `gen/index.velt`) is
    // a change. The host's own objects and link inputs are not the generators' inputs.
    let text = std::fs::read_to_string(stamp::path(&exe)).unwrap_or_default();
    let files = stamp::generator_inputs_of(&text, &exe);
    if let Some(l) = &lock {
        let _ = l.unlock();
        let _ = l.lock_shared();
    }
    let mut command = Command::new(exe);
    // Its arguments are its own: not those a `velt dev` host passes its program.
    command.env_remove(ARGV_VAR).env_remove(SCRIPT_VAR);
    Some(Ok(Host {
        command,
        files,
        inputs: None,
        _lock: lock,
    }))
}

/// The build-cache directory of the host of source `src` and root `root`: `None` without a
/// build cache.
fn home(root: &Path, src: &str) -> Option<std::path::PathBuf> {
    let dir = crate::build_cache::root()?;
    // Absolute: hosts of the same relative root in two directories import different generators.
    let root = vpm::relpath::absolute(root);
    let key = velt_build_cache::Key::of(&[
        b"generate-host-v1",
        &crate::build_cache::compiler_identity().0,
        root.as_os_str().as_encoded_bytes(),
        src.as_bytes(),
        std::env::var("VELT_COMMON_ERRORS")
            .unwrap_or_default()
            .as_bytes(),
    ]);
    Some(dir.join(velt_build_cache::HOSTS).join(&key.hex()[..32]))
}

/// `velt __generate-host <root>`, whose program's arguments (std/process/args_read.velt) are
/// `[root]`, and whose `process.argv[1]` is the running `velt`, as the runtime's arguments are.
fn jit_command(root: &Path, src: &str) -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find `velt`: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg(HOST_COMMAND).arg(root).env(ROOT_SOURCE_ENV, src);
    cmd.env(ARGV_VAR, argv_env(&[root.display().to_string()]));
    cmd.env_remove(SCRIPT_VAR).env_remove("VELT_COMMON_ERRORS");
    guard::pass_depth(&mut cmd);
    Ok(cmd)
}

impl Host {
    /// Run the host on `input` (the requests) and return its standard output
    /// ([`process::run`]: within a time limit, its output capped) and the files its build read.
    pub fn run(mut self, input: &str) -> Result<(Vec<u8>, Vec<String>), process::RunError> {
        let out = process::run(&mut self.command, input)?;
        // The JIT host built itself: what it read is in the file it wrote before it ran.
        if let Some(inputs) = &self.inputs {
            let text = std::fs::read_to_string(&inputs.0).unwrap_or_default();
            self.files = stamp::generator_inputs_of(&text, &inputs.0);
        }
        Ok((out, std::mem::take(&mut self.files)))
    }
}

/// The file a JIT host writes what its build read to: in the temporary directory, named by this
/// process and a count, removed when the host is done.
struct InputsFile(std::path::PathBuf);

impl InputsFile {
    fn new() -> InputsFile {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("velt-generator-inputs-{}-{n}", std::process::id());
        let path = std::env::temp_dir().join(name);
        // One an earlier process of the same id left must not pass for this host's.
        let _ = std::fs::remove_file(&path);
        InputsFile(path)
    }
}

impl Drop for InputsFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `velt __generate-host <virtual root path>`: build the host program (its source in
/// [`ROOT_SOURCE_ENV`]) with the JIT and run it; exits with its exit code.
pub fn host_main(root: &Path) -> ExitCode {
    let Ok(src) = std::env::var(ROOT_SOURCE_ENV) else {
        crate::style::error("velt __generate-host is run by the compiler");
        return ExitCode::from(2);
    };
    let opts = BuildOptions {
        input: root.to_path_buf(),
        root_source: Some(src),
        ..BuildOptions::default()
    };
    let mut sess = Session::new();
    sess.generator_build = true;
    let symbols = crate::dev::process_statics::symbol_table();
    let mut session = velt_codegen_cl::DevSession::new(&symbols);
    session.set_debug_info(false);
    let (compiled, seen) = driver::compile_for_jit_noted(&mut sess, &opts);
    let program =
        match compiled.and_then(|p| driver::check_generator_host(&mut sess, &p).map(|()| p)) {
            Ok(p) => p,
            Err(e) => {
                eprint!("{}", report(&sess, &e));
                return ExitCode::from(1);
            }
        };
    // What the build read, for the compiler that runs this host (`Host::run`): without it the
    // program's stamp would not list the generators' files.
    if let Some(path) = std::env::var_os(INPUTS_ENV) {
        let text = stamp::inputs_text(&sess.sm, &seen, root, &sess.generator_inputs);
        let _ = std::fs::write(path, text);
    }
    let loaded = match session.load_timed(&program, &mut vec![]) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("code generation failed: {e}");
            return ExitCode::from(1);
        }
    };
    let code = loaded.main()();
    std::process::exit(code)
}

fn report(sess: &Session, e: &BuildError) -> String {
    let mut out = String::new();
    for d in &sess.diagnostics {
        out.push_str(&d.render(&sess.sm));
        out.push('\n');
    }
    match e {
        BuildError::Diagnostics => {}
        BuildError::Failed(m) | BuildError::Ice(m) => out.push_str(&format!("error: {m}\n")),
    }
    out
}
