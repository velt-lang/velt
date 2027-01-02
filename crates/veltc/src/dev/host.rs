//! `velt dev --host`: compile the program to VIR, JIT-compile it with Cranelift and run it in
//! this process, allocating with `velt`'s own mimalloc (`process_statics`). The supervisor starts one
//! host per version and stops it before the next; a crash or `process.exit` ends only the host.
//!
//! Under the supervisor (`VELT_DEV_SOCKET` set) the host reports its build (ok or failed, plus
//! the files it read) and, after a good build, waits for `go`: the previous version keeps
//! serving until the new one is ready to start. It then keeps the connection as its reload
//! channel and takes later versions in place (`swap`), while the program runs. With
//! [`QUIET_ENV`] set it prints nothing about its build. With [`DEBUG_INFO_ENV`] set to `0` it
//! does not describe its code to debuggers.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use std::collections::HashSet;
use velt_codegen_cl::{DevSession, JitProgram};

use super::handed::{self, Handed};
use super::kept_start::{Keeper, Place};
use super::swap::Behind;
use crate::cli::DevArgs;
use crate::commands::{build_options, failure_code, report};
use crate::driver::{self, BuildError, BuildOptions, Session};

/// Set for a host the supervisor starts while the running one is still deciding whether it can
/// take the change: its build output would repeat the running host's.
pub const QUIET_ENV: &str = "VELT_DEV_QUIET";

/// `0` turns off the line tables the host registers for debuggers (GDB JIT interface), which
/// saves building an in-memory debug image for every version.
pub const DEBUG_INFO_ENV: &str = "VELT_DEV_DEBUG_INFO";

/// The program has ended, and with it this process does.
static ENDING: AtomicBool = AtomicBool::new(false);

pub(super) extern "C" fn ending() {
    ENDING.store(true, Ordering::Release);
}

extern "C" {
    /// C's: runs `f` when the process ends by `exit`, as a program that calls `process.exit` does.
    fn atexit(f: extern "C" fn()) -> std::ffi::c_int;
}

/// Has the program ended? A reload that is done only now is not reported as one: nothing runs its
/// code, and the supervisor hears of the end as the process goes.
pub(super) fn is_ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

/// When this process started: what it reads of the packages from then on is read once.
static BEGAN: std::sync::OnceLock<std::time::SystemTime> = std::sync::OnceLock::new();

/// The time what this process builds from was read, for `Session::looks`.
pub(super) fn began() -> Option<std::time::SystemTime> {
    BEGAN.get().copied()
}

/// Run the program; exits the process with the program's exit code.
pub fn host_command(args: &DevArgs) -> ExitCode {
    let _ = BEGAN.set(std::time::SystemTime::now());
    #[cfg(unix)]
    super::orphan::end_with_supervisor();
    #[cfg(all(windows, target_arch = "x86_64"))]
    super::fault::install();
    #[cfg(unix)]
    super::fault_unix::install();
    if args.control {
        crate::style::by_a_thread();
    }
    let socket = std::env::var_os(crate::dev::SOCKET_ENV);
    // One started ahead of need stays quiet, also of what is wrong with its options: the supervisor builds
    // the version again where that shows.
    let ahead = std::env::var_os(QUIET_ENV).is_some();
    super::ahead::set(ahead);
    let opts = match at_its_place(&args.build).and_then(|build| options_here(&build)) {
        Ok(opts) => opts,
        Err(msg) => {
            if !ahead {
                crate::style::error(&msg);
            }
            if let (true, Some(socket)) = (args.control, &socket) {
                let failed = super::diagnostics(&Session::new(), &BuildError::Failed(msg));
                let _ = crate::dev::handover::report_build(socket, Some(&failed), &[]);
            }
            return left(1);
        }
    };
    if let Some(graph) = &opts.packages {
        let dir = opts.input.parent().unwrap_or(&opts.input);
        let own = vpm::manifest::find_package_root(dir).unwrap_or_else(|| dir.to_path_buf());
        let all = graph.packages().iter().map(|p| p.root.clone());
        velt_common::shown::uses(all.filter(|root| *root != own).collect(), own);
    }
    // (Before the program's arguments are set, which are no part of it. An editor's `--control` has no
    // version checked behind the program.)
    let mut place = (socket.is_some() && !ahead && !args.control && handed::on())
        .then(|| Place::of(&opts))
        .flatten();
    let takes = std::env::var_os(handed::TAKES_ENV).is_some();
    // (Not for a `velt dev` that the program starts.)
    std::env::remove_var(handed::TAKES_ENV);
    let behind_a_swap = std::env::var_os(handed::BEHIND_ENV).is_some();
    std::env::remove_var(handed::BEHIND_ENV);
    pass_program_args(args.build.input.as_deref().unwrap_or(&opts.input), args);
    // (After these, which are set for the program and not by it.)
    handed::starts();
    let mut sess = Session::new();
    sess.show_details = args.build.timings;
    sess.verbose = args.build.verbose;
    let symbols = super::process_statics::symbol_table();
    let mut session = DevSession::new(&symbols);
    // Lowering's counted types, carried from each version to the next (dev-warm-front-end.md).
    // The first starts from those the last start or debug build of the program left.
    sess.counted_seed = Some(velt_vir::CountedSeed::default());
    sess.dev_start = driver::DevStart::First;
    sess.closures_before = Some(Default::default());
    sess.keep_check = args.build.verbose || super::swap::warm_enabled();
    sess.keep_lowering = super::swap::warm_enabled();
    sess.interfaces = (args.build.verbose || super::swap::warm_enabled()).then(Default::default);
    session.set_debug_info(std::env::var_os(DEBUG_INFO_ENV).is_none_or(|v| v != "0"));
    let read = || {
        if let (true, Some(socket)) = (args.control, &socket) {
            let _ = crate::dev::handover::report_read(socket);
        }
    };
    let c_sources = super::native::Early::of(opts.packages.as_ref());
    // The functions the last start called: their code is made before the program starts, the others' behind it.
    let called = place.as_ref().map(Place::called).unwrap_or_default();
    super::restart_behind::wait_for_test();
    // The version the last process built, if there is one and this process can run it.
    let mut behind = None;
    let handed = (socket.as_ref())
        .filter(|_| !ahead && std::env::var_os(handed::HANDED_ENV).is_some())
        .and_then(|socket| {
            let take = || Ok(Some((handed::take(socket)?, None)));
            let build = (&opts, args.build.verbose);
            run_version(take, RUNS_HANDED, build, &called, &mut session)
        });
    let handed = handed.or_else(|| {
        // (What a version that could not run left there.)
        session = DevSession::new(&symbols);
        let debug_info = std::env::var_os(DEBUG_INFO_ENV).is_none_or(|v| v != "0");
        session.set_debug_info(debug_info);
        let place = place.as_ref()?;
        let take = || {
            let kept = place.take()?;
            Ok(kept.map(|k| (k.version, Some((k.stamp, k.said)))))
        };
        run_version(
            take,
            RUNS_KEPT,
            (&opts, args.build.verbose),
            &called,
            &mut session,
        )
    });
    let mut stamp = None;
    let loaded = match handed {
        Some((loaded, version, with)) => {
            behind = Some(version);
            if let Some((of, said)) = with {
                stamp = Some(of);
                crate::style::write(said);
            }
            Ok(loaded)
        }
        None => {
            // (What a version that could not run left there.)
            session = DevSession::new(&symbols);
            session.set_debug_info(std::env::var_os(DEBUG_INFO_ENV).is_none_or(|v| v != "0"));
            sess.looks = place.as_ref().and_then(|_| began());
            compile_and_load(&mut sess, &opts, &mut session, read)
        }
    };
    // A host started ahead of need stays quiet: the running version reports the same build.
    if !ahead {
        report(&sess, args.build.verbose);
        if let Err(ref err) = loaded {
            failure_code(err);
        }
    }
    // The kept check of a build that loaded, for the reload loop; none is kept otherwise.
    let mut kept = sess.kept.take().filter(|_| loaded.is_ok());
    if let Some(socket) = &socket {
        let mut files = match (&behind, ahead) {
            (Some(version), _) => version.files.clone(),
            (None, true) => super::read_files_ahead(&sess),
            (None, false) => super::read_files(&sess),
        };
        files.extend(c_sources.read_files(opts.packages.as_ref()));
        files.extend(
            driver::prebuilt_library_files(&driver::prebuilt_library_entries())
                .into_iter()
                .map(Into::into),
        );
        let failed = loaded.as_ref().err().map(|e| super::diagnostics(&sess, e));
        let ready = crate::dev::handover::report_build(socket, failed.as_deref(), &files);
        match ready {
            Ok(Some(channel)) => {
                super::ahead::set(false);
                let behind = behind.take();
                let kept = kept.take();
                if let (true, Some(k)) = (args.build.verbose, &kept) {
                    crate::style::line(format_args!("velt dev: {}", super::swap::kept_report(k)));
                }
                sess.kept = kept;
                let own = loaded
                    .is_ok()
                    .then(|| super::edits::Snapshot::of_build(&sess, &opts.input));
                let built_here = behind.is_none();
                let calls_to = place.clone().filter(|_| loaded.is_ok());
                let mut keeper = Keeper::of(place.take(), stamp.take(), &files);
                if built_here {
                    keeper.runs(&mut sess, &files, Duration::ZERO);
                }
                let built = built_here.then_some((&mut sess, own));
                let state = super::swap::Carried::of_start(behind.as_ref(), built).with(keeper);
                let hands = takes && !args.control;
                if let Some(place) = calls_to {
                    place.notes_calls(session.called());
                }
                super::swap::serve_reloads(
                    channel,
                    opts.clone(),
                    session,
                    state,
                    behind,
                    (&args.build, hands, behind_a_swap),
                )
            }
            Ok(None) => {
                // Nobody asks for a reload: only what is left of the code is made behind the program.
                let verbose = args.build.verbose;
                if let Some(program) = behind.as_mut().and_then(|b| b.left(&session)) {
                    let make = move || drop(super::swap::made(session, &program, verbose));
                    let made = std::thread::Builder::new().name("velt-dev-code".into());
                    if let Err(e) = made.spawn(make) {
                        crate::style::error(&format!("velt dev: cannot start a thread: {e}"));
                        return left(1);
                    }
                }
            }
            Err(e) => {
                crate::style::error(&format!("velt dev: {e}"));
                return left(1);
            }
        }
    }
    // No reload loop: the program runs from here on without one.
    drop(kept.take());
    let Ok(loaded) = loaded else {
        return left(1);
    };
    // SAFETY: C's `atexit`, given a function that only writes a word of this process's.
    unsafe { atexit(ending) };
    let code = loaded.main()();
    ending();
    std::process::exit(code)
}

/// What `-v` calls the versions a process runs that it didn't build.
const RUNS_HANDED: &str = "the version handed over";
const RUNS_KEPT: &str = "the version kept from the last start";

/// The stamp and the warnings that go with a version kept on disk.
type With = Option<(String, String)>;

/// Loads the version that `take` gives, `called` so, into `session`, the functions `first` before the program
/// starts and the others behind it (all before it, where there are none); `None`: this process builds the program
/// itself, and `-v` says why, where there was a version.
fn run_version(
    take: impl FnOnce() -> Result<Option<(Handed, With)>, String>,
    called: &str,
    (opts, verbose): (&BuildOptions, bool),
    first: &HashSet<u64>,
    session: &mut DevSession,
) -> Option<(JitProgram, Behind, With)> {
    let start = Instant::now();
    let run = || {
        let Some((version, with)) = take()? else {
            return Ok(None);
        };
        // Its constants are those of the headers as they were: the libraries are of the same ones.
        super::native::load_c_libraries_if(opts, &version.c_libs, || version.holds())?;
        let taken = start.elapsed();
        let loaded = match first.is_empty() {
            true => super::calls_out::load(session, &version.program, &mut vec![])?,
            false => super::calls_out::load_called(session, &version.program, first)?,
        };
        if verbose {
            crate::style::line(format_args!(
                "velt dev: runs {called}: read in {} ms, compiled in {} ms",
                taken.as_millis(),
                (start.elapsed() - taken).as_millis()
            ));
        }
        Ok(Some((loaded, Behind::of(version), with)))
    };
    let ran: Result<_, String> = run();
    if let (Err(why), true) = (&ran, verbose) {
        crate::style::line(format_args!("velt dev: {called} is built here: {why}"));
    }
    ran.ok().flatten()
}

/// The host ends without having run the program: what it said is written first.
fn left(code: u8) -> ExitCode {
    crate::style::flush();
    ExitCode::from(code)
}

/// Where `input` is, for a process that may go to another directory: what the system opens for it here. (A `..`
/// after a link leads elsewhere than its text says, and on Windows `C:main.velt` is no path from this directory
/// alone, so it is the system's to say.)
pub(super) fn place(input: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let place = std::path::absolute(input);
    place.map_err(|e| format!("cannot tell where `{}` is: {e}", input.display()))
}

/// [`build_options`] of a program that runs in this process.
fn options_here(build: &crate::cli::BuildArgs) -> Result<crate::driver::BuildOptions, String> {
    let mut opts = build_options(build)?;
    opts.names_for = crate::commands::names_here(build)?;
    Ok(opts)
}

/// `build` with an input that is found from any directory: the program may change this process's, and each save
/// is built here. It is still named as it was given.
fn at_its_place(build: &crate::cli::BuildArgs) -> Result<crate::cli::BuildArgs, String> {
    let mut build = build.clone();
    if let Some(input) = &mut build.input {
        let cwd = std::env::current_dir().map_err(|e| format!("no current directory: {e}"))?;
        velt_common::shown::as_given(input, &cwd);
        *input = place(input)?;
    }
    Ok(build)
}

/// The program's arguments (`argv()`: the source file, then what follows it on the command
/// line) and Node's `process.argv[1]` (the script; `argv[0]` is the running `velt`), in the
/// variables std reads them from (std/process/args_read.velt): this process's own arguments are
/// velt's. Set first, while this process has one thread.
fn pass_program_args(input: &std::path::Path, args: &DevArgs) {
    use crate::commands::{argv_env, ARGV_VAR, SCRIPT_VAR};
    let mut argv = vec![input.display().to_string()];
    argv.extend(args.args.iter().map(|a| a.to_string_lossy().into_owned()));
    std::env::set_var(ARGV_VAR, argv_env(&argv));
    std::env::set_var(SCRIPT_VAR, vpm::relpath::absolute(input));
}

/// Front end, then JIT, with `read` called once every file is read; the JIT time is recorded as the `jit` stage, with its steps.
fn compile_and_load(
    sess: &mut Session,
    opts: &BuildOptions,
    session: &mut DevSession,
    read: impl FnOnce(),
) -> Result<JitProgram, BuildError> {
    let program = driver::compile_for_jit(sess, opts)?;
    let start = Instant::now();
    super::native::load_c_libraries(opts, &sess.c_libs).map_err(BuildError::Failed)?;
    driver::c_sources::record(sess, start);
    read();
    let start = Instant::now();
    let mut steps = vec![];
    session.knows(std::mem::take(&mut sess.dev_read));
    // The hook library's calls out reach this version (`calls_out.rs`).
    let loaded = super::calls_out::load(session, &program, &mut steps)
        .map_err(|e| BuildError::Failed(format!("code generation failed: {e}")));
    sess.timings.push(("jit", start.elapsed()));
    sess.record_details("jit", &steps);
    if loaded.is_ok() {
        driver::library_runs();
    }
    // What the reload loop's first splice changes (`swap::Carried::dev_program`).
    if loaded.is_ok() && sess.kept_lowering.is_some() {
        sess.dev_program = Some(program);
    }
    loaded
}
