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
use std::time::Instant;

use velt_codegen_cl::{DevSession, JitProgram};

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

/// Run the program; exits the process with the program's exit code.
pub fn host_command(args: &DevArgs) -> ExitCode {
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
    let opts = match build_options(&args.build) {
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
    pass_program_args(&opts.input, args);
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
    let loaded = compile_and_load(&mut sess, &opts, &mut session, read);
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
        let mut files = match ahead {
            true => super::read_files_ahead(&sess),
            false => super::read_files(&sess),
        };
        let named = super::native::source_files(opts.packages.as_ref());
        files.extend(named.into_iter().map(Into::into));
        if let Some(from) = std::env::var_os("VELT_HAND_IN") {
            let list = std::path::Path::new(&from).with_extension("files");
            let list = std::fs::read_to_string(list).unwrap_or_default();
            files.extend(list.lines().map(|l| std::path::PathBuf::from(l).into()));
        }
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
                let seed = sess.counted_seed.take();
                let own = loaded
                    .is_ok()
                    .then(|| super::edits::Snapshot::of_build(&sess, &opts.input));
                let kept = kept.take();
                if let (true, Some(k)) = (args.build.verbose, &kept) {
                    crate::style::line(format_args!("velt dev: {}", super::swap::kept_report(k)));
                }
                let interfaces = sess.interfaces.take();
                let kept_own = kept.as_ref().and(own.clone());
                let kept_files = kept.as_ref().map(|_| driver::copy_files(&sess.sm));
                let state = super::swap::Carried {
                    seed,
                    own,
                    interfaces,
                    kept,
                    kept_own,
                    kept_files,
                    warm: super::swap::warm_enabled(),
                    warm_reloads: 0,
                    kept_lowering: sess.kept_lowering.take(),
                    dev_program: sess.dev_program.take().zip(sess.debug_kept.take()),
                    c: sess.has_c,
                    ahead: Default::default(),
                    closures: sess.closures.take().unwrap_or_default(),
                };
                super::swap::serve_reloads(channel, opts.clone(), session, state, &args.build)
            }
            Ok(None) => {}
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

/// The host ends without having run the program: what it said is written first.
fn left(code: u8) -> ExitCode {
    crate::style::flush();
    ExitCode::from(code)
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
    let program = match std::env::var_os("VELT_HAND_IN") {
        Some(from) => hand_in(from.as_ref()),
        None => driver::compile_for_jit(sess, opts)?,
    };
    if let Some(to) = std::env::var_os("VELT_HAND_OUT") {
        hand_out(sess, &program, to.as_ref());
    }
    super::native::load_c_libraries(opts, &sess.c_libs).map_err(BuildError::Failed)?;
    read();
    let start = Instant::now();
    let mut steps = vec![];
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

/// Trial: `program` written out for another process.
fn hand_out(sess: &Session, program: &velt_vir::vir::Program, to: &std::path::Path) {
    if let (Some(seed), Some(closures)) = (&sess.counted_seed, &sess.closures) {
        std::fs::write(to.with_extension("seed"), seed.to_text()).unwrap();
        std::fs::write(to.with_extension("closures"), closures.to_text()).unwrap();
    }
    let start = Instant::now();
    let bytes = velt_vir::vir::codec::encode(program);
    let encoded = start.elapsed();
    std::fs::write(to, &bytes).unwrap();
    let written = start.elapsed();
    if let Some((file, symbols)) = velt_codegen_cl::loaded_hook_library() {
        let text = format!("{}\n{}", file.display(), symbols.join("\n"));
        std::fs::write(to.with_extension("lib"), text).unwrap();
    }
    let back = velt_vir::vir::codec::decode(&bytes).expect("decodes");
    assert!(
        velt_vir::vir::codec::encode(&back) == bytes,
        "the same again"
    );
    assert!(
        format!("{back:?}") == format!("{program:?}"),
        "the same program"
    );
    crate::style::line(format_args!(
        "hand: out {} functions {} statics {} locals {} bytes; encode {:.1} ms, with write {:.1} ms",
        program.funcs.len(),
        program.statics.len(),
        program.funcs.iter().map(|f| f.locals.len()).sum::<usize>(),
        bytes.len(),
        encoded.as_secs_f64() * 1e3,
        written.as_secs_f64() * 1e3,
    ));
}

/// Trial: the program another process wrote.
fn hand_in(from: &std::path::Path) -> velt_vir::vir::Program {
    let start = Instant::now();
    let bytes = std::fs::read(from).unwrap();
    let read = start.elapsed();
    let program = velt_vir::vir::codec::decode(&bytes).expect("decodes");
    let decoded = start.elapsed();
    if let Ok(text) = std::fs::read_to_string(from.with_extension("lib")) {
        let mut lines = text.lines().map(String::from);
        let file = lines.next().unwrap();
        velt_codegen_cl::load_hook_library(file.as_ref(), &lines.collect::<Vec<_>>()).unwrap();
    }
    crate::style::line(format_args!(
        "hand: in {} bytes; read {:.1} ms, decoded {:.1} ms, library {:.1} ms",
        bytes.len(),
        read.as_secs_f64() * 1e3,
        decoded.as_secs_f64() * 1e3,
        start.elapsed().as_secs_f64() * 1e3,
    ));
    program
}

/// Trial: the version a restart runs, written for the process that runs it.
pub(super) fn hand_next(
    program: &velt_vir::vir::Program,
    seed: Option<&velt_vir::CountedSeed>,
    closures: &velt_sema::ClosureNames,
    files: &[crate::dev::handover::ReadFile],
) {
    let Some(dir) = std::env::var_os("VELT_HAND_DIR") else {
        return;
    };
    let start = Instant::now();
    let to = std::path::Path::new(&dir).join("hand.vir");
    let bytes = velt_vir::vir::codec::encode(program);
    let encoded = start.elapsed();
    let list: Vec<_> = files.iter().map(|f| f.path.display().to_string()).collect();
    std::fs::write(to.with_extension("files"), list.join("\n")).unwrap();
    std::fs::write(to.with_extension("closures"), closures.to_text()).unwrap();
    std::fs::write(
        to.with_extension("seed"),
        seed.map_or(String::new(), |s| s.to_text()),
    )
    .unwrap();
    if let Some((file, symbols)) = velt_codegen_cl::loaded_hook_library() {
        let text = format!("{}\n{}", file.display(), symbols.join("\n"));
        std::fs::write(to.with_extension("lib"), text).unwrap();
    }
    std::fs::write(&to, &bytes).unwrap();
    crate::style::line(format_args!(
        "hand: next {} bytes, encoded {:.1} ms, all written {:.1} ms",
        bytes.len(),
        encoded.as_secs_f64() * 1e3,
        start.elapsed().as_secs_f64() * 1e3,
    ));
}
