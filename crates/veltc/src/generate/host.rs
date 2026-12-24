//! The generator host: the program that runs the generators a build needs (std's
//! `velt/generate` `serve` loop over them), built by the same compiler.
//!
//! It is built once into an executable in the build cache (`generate-host/<key>/host`, with its
//! own build stamp, so a host whose generators did not change is neither compiled nor linked
//! again) and run as a child process: a crash, an uncaught `throw` or `process.exit` in a
//! generator ends the host, not the compiler. Without a build cache it is JIT-compiled and run
//! by `velt __generate-host`, as `velt dev --host` runs a program.

use std::path::Path;
use std::process::{Command, ExitCode};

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

/// The host for the generators `src` imports (`root`: its virtual path, which their relative
/// imports resolve from; `serves`: their modules and functions, for std's). `Err`: the host does not build, with its diagnostics as text.
pub(super) fn prepare(
    root: &Path,
    src: &str,
    serves: &[(String, String)],
    packages: Option<&vpm::PackageGraph>,
) -> Result<Host, String> {
    // The toolchain's host of std's generators, while the build cache has none of its own
    // ([`super::shipped`]).
    let cached = home(root, src).is_some_and(|h| h.join(super::shipped::EXE).is_file());
    if let Some((exe, files)) = (!cached)
        .then(|| super::shipped::find(root, serves))
        .flatten()
    {
        let mut command = Command::new(exe);
        command.env_remove(ARGV_VAR).env_remove(SCRIPT_VAR);
        return Ok(Host {
            command,
            files,
            inputs: None,
            _lock: None,
        });
    }
    match executable(root, src, packages) {
        Some(built) => built,
        None => {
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
    }
}

/// The cached executable host: `None` without a build cache.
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
    let lock = std::fs::File::create(home.join("lock")).ok();
    if let Some(l) = &lock {
        let _ = l.lock();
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
    let built = stamp::required(|| driver::build(&mut sess, &opts));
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
    ]);
    Some(dir.join("generate-host").join(&key.hex()[..32]))
}

/// `velt __generate-host <root>`, whose program's arguments (std/process/args_read.velt) are
/// `[root]`, and whose `process.argv[1]` is the running `velt`, as the runtime's arguments are.
fn jit_command(root: &Path, src: &str) -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find `velt`: {e}"))?;
    let mut cmd = Command::new(exe);
    cmd.arg(HOST_COMMAND).arg(root).env(ROOT_SOURCE_ENV, src);
    cmd.env(ARGV_VAR, argv_env(&[root.display().to_string()]));
    cmd.env_remove(SCRIPT_VAR);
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
