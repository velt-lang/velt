//! `velt dev`: the fast edit loop (docs/internals/design/hot-reload.md, phases 1–2).
//!
//! - [`supervisor`]: builds, starts the program, watches the files the build read and restarts
//!   on a change; a failed build leaves the old version running.
//! - [`host`]: `velt dev --host`, the child that compiles the program to VIR, JIT-compiles it
//!   and runs it inside this `velt` process (no link, no new executable for the OS to check).
//! - [`control`]: `--control`, the loop for a program that starts `velt dev` (an editor): it builds
//!   when told, and says what happened in lines of JSON.
//! - [`listeners`]: the dev channel; the supervisor owns listening sockets and hands them to every
//!   version, so a restart refuses no connection.
//! - `kept_start`: the version that ran last, on disk, which the next start of an unchanged program runs.
//! - [`script`]: `--js`, a page's script kept as it is now.
//! - [`versions`]: one executable per version in `--exe` mode, deleted once it has exited.
//! - [`child`], [`watch`]: process control and change detection (OS notifications, polling as
//!   the fallback), shared with `velt test --watch` ([`test_watch`]);
//! - `interrupt`: Ctrl-C, SIGTERM and friends let the supervisor stop the program and wait for
//!   it before exiting; `orphan` ends a host whose supervisor was killed, and on Windows `job` ties
//!   programs to the supervisor.

pub(crate) mod ahead;
mod asks;
mod calls_out;
mod child;
mod control;
mod edits;
#[cfg(all(windows, target_arch = "x86_64"))]
mod fault;
#[cfg(unix)]
mod fault_unix;
mod first_watch;
mod handed;
pub mod handover;
mod host;
pub(crate) mod host_exports;
mod interrupt;
#[cfg(windows)]
pub(crate) mod job;
mod kept_start;
mod listeners;
mod local_files;
mod native;
#[cfg(unix)]
mod orphan;
pub(crate) mod packages;
pub(crate) mod process_statics;
mod restart_behind;
mod script;
mod settle;
mod supervisor;
mod swap;
mod told;
mod versions;
mod watch;

use std::process::ExitCode;

use crate::cli::DevArgs;
use crate::commands::test::Outcome;

pub use control::Lines;
pub use host::host_command;

/// Names the supervisor's dev channel (handover), in the environment of the programs it starts.
pub const SOCKET_ENV: &str = "VELT_DEV_SOCKET";

/// `velt dev` (supervisor modes). Runs until interrupted.
pub fn dev_command(args: DevArgs) -> ExitCode {
    if args.control {
        let Err(msg) = control::run(args);
        crate::style::error(&msg);
        return ExitCode::from(1);
    }
    match supervisor::Supervisor::new(args) {
        Ok(supervisor) => supervisor.run(),
        Err(msg) => {
            crate::style::error(&msg);
            ExitCode::from(1)
        }
    }
}

/// What a build of `sess` that failed with `err` says, as `check --json` lists it.
fn diagnostics(sess: &crate::driver::Session, err: &crate::driver::BuildError) -> String {
    use crate::driver::BuildError;
    let failure = match err {
        BuildError::Diagnostics => None,
        BuildError::Failed(msg) => Some(msg.clone()),
        BuildError::Ice(msg) => Some(format!("internal compiler error: {msg}")),
    };
    crate::commands::check::report_json(sess, failure.as_deref(), &[])["diagnostics"].to_string()
}

/// The source files the build of `sess` read, with what it read of them. One whose text nothing
/// has read yet (most of std's) is not read for this. Nor is there anything to watch of code that a
/// generator wrote.
fn read_files(sess: &crate::driver::Session) -> Vec<handover::ReadFile> {
    let mut files = files_of(sess, false);
    files.extend(sess.sm.missed().iter().cloned().map(Into::into));
    files
}

/// [`read_files`] of a version built ahead of need, which the supervisor takes only while each file holds
/// what was read of it. What the generators read isn't among them: where that is other now, the code they
/// wrote is, as files that nowhere hold it.
///
/// A generator saved after this and before the supervisor looks, a moment later, is not seen; nor does an
/// edit of a generator alone start a reload.
fn read_files_ahead(sess: &crate::driver::Session) -> Vec<handover::ReadFile> {
    let mut files = read_files(sess);
    if !crate::driver::stamp::holds(&sess.generator_inputs) {
        files.extend(files_of(sess, true));
    }
    files
}

/// The files of `sess` that a generator wrote, or the others.
fn files_of(sess: &crate::driver::Session, generated: bool) -> Vec<handover::ReadFile> {
    let files = (sess.sm.files())
        .filter(|(_, f)| f.path.starts_with(crate::generate::GENERATED_DIR) == generated)
        .map(|(_, f)| handover::ReadFile {
            path: f.path.clone(),
            contents: (!f.is_unread()).then(|| f.written_hash()),
        });
    files.collect()
}

/// `velt test --watch`: run the tests, then again after every change to a file they read.
pub fn test_watch(mut run: impl FnMut() -> Result<Outcome, String>) -> ! {
    let mut watcher = watch::Watcher::default();
    loop {
        let snapshot = watcher.snapshot();
        match run() {
            Ok(outcome) => watcher.set(outcome.watched, &snapshot),
            // Nothing was read (e.g. a bad path); keep watching what worked before.
            Err(msg) => crate::style::error(&msg),
        }
        crate::style::line(format_args!("velt test: waiting for changes"));
        while watcher.poll().is_none() {
            std::thread::sleep(watch::POLL);
        }
    }
}
