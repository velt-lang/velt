//! The `velt dev` loop: build, start the program, watch the files the build read, and on a
//! change build the new version while the old one keeps running. A failed build prints its
//! diagnostics and leaves the old version serving; a good one replaces it.
//!
//! - JIT mode (default): the new version is a `velt dev --host` child that compiles and
//!   JIT-compiles the program itself, reports `built ok|failed` with the files it read over the
//!   dev channel and waits; only then is the old version stopped and the new one told to go. The
//!   supervisor does not compile at all, and the new version's compile overlaps the old one's
//!   serving. While a host runs, a change first goes to it over its reload channel: it swaps
//!   the changed code into the running program (state survives), or says why it must restart.
//!   After a restart (the same kind of edit likely follows), a new host starts together with
//!   the next request (quietly: the running host reports the build), so a restart doesn't wait
//!   for two front-end runs one after the other; it is ended unused after a swap. Not on
//!   Windows, where the second host costs more than it saves.
//!   A swap that leaves old code in use is followed by a restart made ready beside the program
//!   (`restart_behind`).
//! - `--exe` mode: the supervisor links an executable per version (`versions`), then swaps the
//!   processes.
//!
//! Interrupted (Ctrl-C, SIGTERM, SIGHUP; console events on Windows), the supervisor stops the
//! program the way a reload does, waits for it and exits with 128 + the signal (130 on Windows). In JIT mode
//! that is at once, also while a version is built; in `--exe` mode once the build under way is done.
//! A generator or a C compiler that a host runs is not waited for: where the signal reaches the
//! supervisor alone (`kill`), it goes on to its own end. (On Windows the job object ends it.)

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::cli::{DevArgs, DevMode, Emit};
use crate::commands::{build_options, failure_code, report};
use crate::driver::{self, Artifact, BuildError, OutputPaths, Session};

use crate::dev::handover::reload::Reloaded;
use crate::dev::handover::{ReadFile, Stream};

use super::ahead::Word;
use super::asks::ask;
use super::child::{Launch, Running};
use super::first_watch::first_watcher;
use super::handed::{self, BEHIND_ENV, HANDED_ENV, HANDS_ENV, TAKES_ENV};
use super::handover::TELLS_WHO;
use super::host::QUIET_ENV;
use super::interrupt;
use super::listeners::{Built, Handover, Report};
use super::local_files::{later, LocalFiles};
use super::packages::manifest_files;
use super::restart_behind::Behind;
use super::script::{Listeners, Script, SCRIPT_ENV};
use super::told::{self, Answers, LastWord, Told};
use super::versions::Versions;
use super::watch::{Watcher, POLL};

mod last_report;
#[path = "panics.rs"]
mod panics;
use last_report::{heard, LAST_REPORT};
use panics::{after_panic, lost_host_message};

/// Supervisor state for one `velt dev` session.
pub struct Supervisor {
    args: DevArgs,
    watcher: Watcher,
    pub(super) running: Option<Running>,
    /// JIT mode: the running host's reload channel.
    pub(super) channel: Option<Arc<Stream>>,
    /// Environment every program version gets (the dev channel).
    env: Vec<(OsString, OsString)>,
    /// `--exe` mode: the version executables (set up by the first build).
    versions: Option<Versions>,
    /// The dev channel server (listener handover, build reports, stop channels).
    pub(super) dev_socket: Handover,
    /// Build reports from JIT hosts.
    reports: Receiver<Built>,
    /// Whether the last reload ended in a restart: the next one likely does too (the same
    /// kind of edit again), so its host starts ahead of need.
    last_restarted: bool,
    /// The manifest's and lockfile's modification times when the last build started.
    manifest_seen: Vec<Option<SystemTime>>,
    /// The `package.local.velt` files, which are fixed at the start.
    local: LocalFiles,
    /// When the running version started (how long it ran picks the delay of a restart after a
    /// panic).
    pub(super) started: Option<Instant>,
    /// Versions in a row that ended with [`PANIC_EXIT`] before [`STABLE_RUN`]: each waits twice
    /// as long before it starts again ([`after_panic`]).
    quick_panics: u32,
    /// The version that runs, as the process before it built it (`dev/handed.rs`): what a restart runs
    /// until the next save.
    pub(super) handed: Option<Arc<Vec<u8>>>,
    /// What a host found of the version it was handed.
    last_word: LastWord,
    answers: Answers,
    /// The version that ran wasn't what its sources give and is stopped: the next rebuild starts it again.
    unlike: bool,
    /// Why the next rebuild runs without a change: the running version ended with this exit
    /// code (a panic, [`PANIC_EXIT`]), so the same sources start again.
    restart_after: Option<i32>,
    /// A process made ready to take the running one's place without a save.
    pub(super) behind: Option<Behind>,
    /// A page's script (`--js`).
    script: Option<Script>,
}

/// What a version ends with when it panics (uncaught, or a handler's under the executor in Velt,
/// #2718): `velt dev` starts it again, keeping its listeners (#2649's owner decision), as the
/// default executor's server answers such a request with a 500 and goes on. Always: a request
/// that panics right after a restart (a browser retrying the one that ended the last version)
/// must not leave the server down.
const PANIC_EXIT: i32 = 101;

/// Why [`Supervisor::wait_for_change`] returned.
enum Wake {
    /// The watched files changed (since then).
    Changed(Instant),
    /// The running version ended with this exit code ([`PANIC_EXIT`]), and its restart is due.
    Ended(i32),
}

/// How one rebuild ended.
enum Outcome {
    /// The new version runs; the build read these files.
    Replaced(Vec<ReadFile>),
    /// The running host swapped in this many changed functions; the build read these files.
    Swapped(usize, Vec<ReadFile>),
    /// The running host could not take the new version (the reason), so it was restarted.
    Restarted(String, Vec<ReadFile>),
    /// The running host died (or stopped answering) during the reload, which it should never
    /// do (what happened); a new one runs the new version.
    Recovered(String, Vec<ReadFile>),
    /// The build failed; it read these files.
    Failed(Vec<ReadFile>),
}

impl Supervisor {
    /// Prepare a session (starts the dev channel server).
    pub fn new(args: DevArgs) -> Result<Supervisor, String> {
        let local = LocalFiles::hold(args.build.input.as_deref());
        let (tx, reports) = std::sync::mpsc::channel();
        let last_word = LastWord::default();
        let word = last_word.clone();
        let listeners = args.js.as_ref().map(|_| Listeners::default());
        let dev_socket = Handover::start(listeners.clone(), move |report| match report {
            Report::Built(built) => {
                let _ = tx.send(built);
            }
            Report::Told(pid, told) => word.put(pid.unwrap_or(0), told),
            Report::Read(_) => {}
        })?;
        let mut env = vec![(
            crate::dev::SOCKET_ENV.into(),
            dev_socket.name().to_os_string(),
        )];
        interrupt::install();
        super::settle::settle_lockfile(&args.build);
        let script = match (&args.js, listeners) {
            (Some(page), Some(told)) => Some(Script::start(page, args.build.locked, told)?),
            _ => None,
        };
        env.extend((script.iter()).map(|s| (SCRIPT_ENV.into(), s.dir().into())));
        let cache = vpm::Locations::from_env().ok().map(|loc| loc.cache);
        let mut watcher = first_watcher(
            Watcher::default(),
            watched_input(&args).as_deref(),
            cache.as_deref(),
        );
        watcher.seed_files(local.held().to_vec());
        Ok(Supervisor {
            args,
            watcher,
            running: None,
            channel: None,
            env,
            versions: None,
            dev_socket,
            reports,
            manifest_seen: vec![],
            local,
            last_restarted: false,
            started: None,
            quick_panics: 0,
            restart_after: None,
            handed: None,
            last_word,
            answers: Answers::default(),
            unlike: false,
            behind: None,
            script,
        })
    }

    /// Run until the process is interrupted (Ctrl-C ends the supervisor and the program).
    pub fn run(mut self) -> ! {
        let mut since = Instant::now();
        let mut first = true;
        loop {
            self.rebuild(since, first);
            first = false;
            self.exit_if_interrupted();
            since = match self.wait_for_change() {
                Wake::Changed(since) => since,
                Wake::Ended(code) => {
                    self.restart_after = Some(code);
                    Instant::now()
                }
            };
            self.give_up_behind();
        }
    }

    /// Build the current sources; on success the new version replaces the running one.
    fn rebuild(&mut self, since: Instant, first: bool) {
        let snapshot = self.watcher.snapshot();
        let manifest_stamps = self.manifest_stamps();
        let outcome = match self.args.mode {
            DevMode::Exe => self.rebuild_exe(),
            DevMode::Jit | DevMode::Host => self.reload_jit(),
        };
        let outcome = match (self.restart_after.take(), outcome) {
            (Some(code), Outcome::Replaced(files)) => {
                Outcome::Restarted(format!("the program exited with code {code}"), files)
            }
            (_, outcome) => outcome,
        };
        let again = std::mem::take(&mut self.unlike);
        self.manifest_seen = manifest_stamps;
        let mut manifest = manifest_files(watched_input(&self.args).as_deref());
        manifest.extend_from_slice(self.local.held());
        let manifest: Vec<ReadFile> = manifest.into_iter().map(ReadFile::from).collect();
        let ms = since.elapsed().as_millis();
        match outcome {
            Outcome::Replaced(files) => {
                self.watcher
                    .set(files.into_iter().chain(manifest), &snapshot);
                let verb = match (first, again) {
                    (true, _) => "started",
                    (_, true) => "started again from a build",
                    _ => "reloaded",
                };
                crate::style::line(format_args!("velt dev: {verb} in {ms} ms"));
            }
            Outcome::Swapped(functions, files) => {
                crate::style::line(format_args!("velt dev: {} in {ms} ms", swapped(functions)));
                self.watcher
                    .set(files.into_iter().chain(manifest), &snapshot);
            }
            Outcome::Restarted(reason, files) => {
                self.watcher
                    .set(files.into_iter().chain(manifest), &snapshot);
                crate::style::line(format_args!("velt dev: restarted ({reason}) in {ms} ms"));
            }
            Outcome::Recovered(what, files) => {
                self.watcher
                    .set(files.into_iter().chain(manifest), &snapshot);
                crate::style::line(format_args!("velt dev: {what}; restarted it in {ms} ms"));
            }
            Outcome::Failed(files) => {
                self.watcher
                    .add(files.into_iter().chain(manifest), &snapshot);
                let still = if self.running.is_some() {
                    " (the previous version keeps running)"
                } else {
                    ""
                };
                crate::style::line(format_args!(
                    "velt dev: build failed{still}; waiting for changes"
                ));
            }
        }
    }

    /// JIT mode: let the running host take the new version in place if it can; otherwise
    /// replace it with a new host.
    fn reload_jit(&mut self) -> Outcome {
        let outcome = self.reload_jit_inner();
        match outcome {
            Outcome::Restarted(..) | Outcome::Recovered(..) => self.last_restarted = true,
            Outcome::Swapped(..) | Outcome::Replaced(_) => self.last_restarted = false,
            Outcome::Failed(_) => {}
        }
        outcome
    }

    /// After a restart, the next host starts in parallel with the request, once the running one says that
    /// one may ([`Word`]; where reports can be told apart by process id: a host given up on may still
    /// report later).
    /// After a swap it starts only when the running host expects a restart
    /// (`edits::runs_once`): a second front end beside the running host's would only slow a swap down.
    fn reload_jit_inner(&mut self) -> Outcome {
        let alive = self.running.as_mut().is_some_and(|r| r.exited().is_none());
        if !(alive && self.channel.is_some()) {
            // A program that ended starts again as it was, unless a save came.
            if self.restart_after.is_none() || !self.watcher.changed().is_empty() {
                self.handed = None;
            }
            return self.rebuild_jit(None);
        }
        // A host installs changed dependencies when it starts; one that may be killed unused
        // must not be in the middle of that.
        let manifest_changed = self.manifest_stamps() != self.manifest_seen;
        let after_restart = AHEAD_AFTER_A_RESTART && self.last_restarted;
        let mut spare = None;
        let ahead = |word: Word| {
            if TELLS_WHO && (word.likely || after_restart) {
                let refused = match manifest_changed {
                    true => Some("package.velt changed".into()),
                    false => word.refused,
                };
                spare = self.start_ahead(refused, word.likely);
            }
        };
        let reply = match &self.channel {
            Some(channel) => {
                let answer = match ask(channel, self.watcher.changed(), ahead) {
                    Ok(answer) => answer,
                    Err(code) => {
                        self.discard(spare);
                        self.exit(code)
                    }
                };
                self.handed = (answer.program.filter(|_| !manifest_changed)).map(handed::kept);
                answer.reply
            }
            None => return self.rebuild_jit(spare),
        };
        match reply {
            Ok(Reloaded::Swapped { functions, files }) if !self.has_ended() => {
                self.discard(spare);
                Outcome::Swapped(functions, files)
            }
            Ok(Reloaded::Failed { files, .. }) => {
                self.discard(spare);
                Outcome::Failed(files)
            }
            Ok(Reloaded::Restart { reason, .. }) => {
                // What was started ahead builds what is there already.
                let spare = match self.handed {
                    Some(_) => {
                        self.discard(spare);
                        None
                    }
                    None => spare,
                };
                match self.rebuild_jit(spare) {
                    Outcome::Replaced(files) => Outcome::Restarted(reason, files),
                    other => other,
                }
            }
            // The host went away (crashed or exited meanwhile, perhaps with the new code already
            // taken in, which nothing runs): say so and start a new one.
            Ok(Reloaded::Swapped { .. }) | Err(_) => {
                let what = self.lost_host();
                match self.rebuild_jit(spare) {
                    Outcome::Replaced(files) => Outcome::Recovered(what, files),
                    other => {
                        crate::style::line(format_args!("velt dev: {what}"));
                        other
                    }
                }
            }
        }
    }

    /// Has the running host exited?
    fn has_ended(&mut self) -> bool {
        (self.running.as_mut()).is_some_and(|r| r.exited().is_some())
    }

    /// What became of the running host after its reload channel failed.
    fn lost_host(&mut self) -> String {
        // The channel closes as the process ends: its exit status follows at once.
        let status = (self.running.as_mut()).and_then(|r| r.wait_status(LOST_HOST_GRACE));
        lost_host_message(status)
    }

    /// The modification times of the manifest and lockfile.
    fn manifest_stamps(&self) -> Vec<Option<SystemTime>> {
        manifest_files(watched_input(&self.args).as_deref())
            .iter()
            .chain(self.local.held())
            .map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .collect()
    }

    /// Start a JIT host (`quiet`: one that prints nothing about its build).
    ///
    /// One that isn't quiet runs the version the last process built, where that is this one.
    pub(super) fn start_host(&self, quiet: bool) -> Result<Running, String> {
        let mut launch = host_launch(&self.args, &self.env)?;
        launch.env.push((TAKES_ENV.into(), "1".into()));
        launch.env.push((BEHIND_ENV.into(), "1".into()));
        if quiet {
            launch.env.push((QUIET_ENV.into(), "1".into()));
            return Running::start(&launch);
        }
        let Some(program) = self.handed.clone() else {
            return Running::start(&launch);
        };
        launch.env.push((HANDED_ENV.into(), "1".into()));
        self.dev_socket.offer(program, || {
            let host = Running::start(&launch)?;
            let id = host.id();
            Ok((host, id))
        })
    }

    /// Starts the next version's host beside the running one, unless `refused` says why not; `likely`:
    /// for this save, not for the one before.
    fn start_ahead(&self, refused: Option<String>, likely: bool) -> Option<Running> {
        let started = refused.map_or_else(|| self.start_host(true), Err);
        if self.args.build.verbose {
            let why = match likely {
                true => "main changed",
                false => "the last save restarted",
            };
            let said = match &started {
                Ok(_) => "starts beside this one".to_string(),
                Err(e) => format!("doesn't start beside this one: {e}"),
            };
            crate::style::line(format_args!("velt dev: {why}: the next version {said}"));
        }
        started.ok()
    }

    /// End a host that was started ahead of need and not needed after all.
    fn discard(&self, spare: Option<Running>) {
        if let Some(spare) = spare {
            spare.kill(&self.dev_socket);
        }
    }

    /// JIT mode: start a host (or take `spare`, a quiet one already started), wait for its
    /// build report, then replace the running one.
    fn rebuild_jit(&mut self, spare: Option<Running>) -> Outcome {
        let quiet = spare.is_some();
        // (Without the report of one that was started ahead the program is built once more.)
        let last = if quiet { Duration::ZERO } else { LAST_REPORT };
        let mut candidate = match spare.map_or_else(|| self.start_host(false), Ok) {
            Ok(candidate) => candidate,
            Err(msg) => {
                crate::style::error(&msg);
                return Outcome::Failed(vec![]);
            }
        };
        loop {
            if let Some(code) = interrupt::interrupted() {
                candidate.kill(&self.dev_socket);
                self.exit(code);
            }
            match heard(&self.reports, last, || candidate.exited()) {
                // A report from a host given up on earlier.
                Ok(built) if built.pid.is_some_and(|pid| pid != candidate.id()) => {}
                // A host started ahead of need began at the first notice of the change, and may
                // have read a file that was still being written.
                Ok(built) if quiet && !built.files.iter().all(ReadFile::is_current) => {
                    if self.args.build.verbose {
                        crate::style::line(format_args!(
                            "velt dev: the version built ahead read a file that changed: again"
                        ));
                    }
                    candidate.kill(&self.dev_socket);
                    return self.rebuild_jit(None);
                }
                Ok(built) if built.ok => {
                    self.stop_running();
                    // A host that cannot receive `go` has died; its exit is reported later.
                    let _ = crate::dev::handover::reply_go(&built.stream);
                    self.running = Some(candidate);
                    self.started = Some(Instant::now());
                    self.channel = Some(Arc::new(built.stream));
                    return Outcome::Replaced(built.files);
                }
                // A quiet host printed nothing: build again where the diagnostics show (the
                // sources changed since the running host built them).
                Ok(_) if quiet => {
                    self.say_ahead_did_not_build();
                    candidate.kill(&self.dev_socket);
                    return self.rebuild_jit(None);
                }
                // The host printed the diagnostics and exits by itself.
                Ok(built) => return Outcome::Failed(built.files),
                Err(None) => {}
                Err(Some(code)) => {
                    // What it reported came while something else was waited for.
                    if quiet {
                        self.say_ahead_did_not_build();
                        return self.rebuild_jit(None);
                    }
                    crate::style::line(format_args!(
                        "velt dev: the new version exited with code {code} before it was ready"
                    ));
                    return Outcome::Failed(vec![]);
                }
            }
        }
    }

    /// With `-v`: the version built ahead ended, and the program is built once more.
    fn say_ahead_did_not_build(&self) {
        if self.args.build.verbose {
            crate::style::line(format_args!(
                "velt dev: the version built ahead did not build: again"
            ));
        }
    }

    /// `--exe` mode: build an executable, then swap the processes.
    fn rebuild_exe(&mut self) -> Outcome {
        let mut sess = Session::new();
        sess.verbose = self.args.build.verbose;
        let versions = &mut self.versions;
        let mut manifests = vec![];
        let launch = build_exe(&self.args, &self.env, &mut sess, &mut manifests, |exe| {
            next_output(versions, exe)
        });
        report(&sess, self.args.build.verbose);
        let mut files = super::read_files(&sess);
        files.extend(manifests.into_iter().map(ReadFile::from));
        let launch = match launch {
            Ok(launch) => launch,
            Err((err, output)) => {
                failure_code(&err);
                self.retire(output);
                return Outcome::Failed(files);
            }
        };
        self.stop_running();
        match Running::start(&launch) {
            Ok(running) => {
                self.running = Some(running);
                self.started = Some(Instant::now());
                Outcome::Replaced(files)
            }
            Err(msg) => {
                crate::style::error(&msg);
                self.retire(launch.output);
                Outcome::Failed(files)
            }
        }
    }

    pub(super) fn stop_running(&mut self) {
        self.channel = None;
        if let Some(old) = self.running.take() {
            let output = old.stop(&self.dev_socket);
            self.retire(output);
        }
    }

    /// Delete a finished version's executable (now or on a later sweep).
    fn retire(&mut self, output: Option<PathBuf>) {
        if let (Some(versions), Some(output)) = (self.versions.as_mut(), output) {
            versions.retire(output);
        }
    }

    /// Wait until the watched files change; meanwhile report when the program exits by itself,
    /// and return when one that panicked ([`PANIC_EXIT`]) is due to start again. A change first
    /// rebuilds at once (and the next panic counts from no quick ones).
    fn wait_for_change(&mut self) -> Wake {
        let mut restart: Option<(Instant, i32)> = None;
        loop {
            // The running host makes sure of what it reads (`swap`); a build that replaces the
            // program reads files that have settled.
            let reloads = self.channel.is_some() && self.running.is_some();
            self.watcher.report_at_once(reloads);
            self.watcher.wait(POLL);
            self.exit_if_interrupted();
            if let Some(since) = self.watcher.poll() {
                self.quick_panics = 0;
                self.answers.saved();
                return Wake::Changed(since);
            }
            for file in self.local.appeared() {
                crate::style::line(format_args!("velt dev: {}", later(&file)));
            }
            if self.is_told() {
                return Wake::Changed(Instant::now());
            }
            if let Some((_, code)) = restart.filter(|(at, _)| Instant::now() >= *at) {
                return Wake::Ended(code);
            }
            if let Some(versions) = self.versions.as_mut().filter(|v| v.pending()) {
                versions.sweep();
            }
            // Any other host that reports was given up on (its connection is dropped).
            while let Ok(built) = self.reports.try_recv() {
                self.behind_built(built);
            }
            self.look_after_behind();
            if let Some(code) = self.running.as_mut().and_then(Running::exited) {
                self.channel = None;
                if let Some(done) = self.running.take() {
                    let output = done.stop(&self.dev_socket);
                    self.retire(output);
                }
                let ran = self.started.take().map(|t| t.elapsed());
                if code != PANIC_EXIT {
                    crate::style::line(format_args!(
                        "velt dev: program exited with code {code}; waiting for changes"
                    ));
                    continue;
                }
                let (quick, delay) = after_panic(ran, self.quick_panics);
                self.quick_panics = quick;
                if delay.is_zero() {
                    return Wake::Ended(code);
                }
                crate::style::line(format_args!(
                    "velt dev: program exited with code {code} {} ms after it started; restarting in {} s (or on a change)",
                    ran.unwrap_or_default().as_millis(),
                    delay.as_secs()
                ));
                restart = Some((Instant::now() + delay, code));
            }
        }
    }

    /// Has the running host found something of the version it was handed that the next rebuild answers?
    fn is_told(&mut self) -> bool {
        let Some((host, told)) = self.last_word.take() else {
            return false;
        };
        let runs = self.running.as_ref().is_some_and(|r| r.id() == host);
        let rebuilds = self.answers.rebuilds(&told, runs);
        let told = match told {
            Told::Stale { reason, program } if runs => {
                self.restart_behind(reason, program);
                return false;
            }
            Told::NoneLeft if runs => {
                self.none_left();
                return false;
            }
            told => told,
        };
        if let Told::Unlike(why) = told {
            // Neither this version nor another runs without a build from here on.
            self.handed = None;
            self.env.push((HANDS_ENV.into(), "off".into()));
            let what = told::unlike(&why);
            let then = match runs {
                true => "; it is stopped, and starts again from a build",
                false => "",
            };
            crate::style::error(&format!("velt dev: {what}{then}"));
            // Not even while that is built, which may fail: what it does isn't what its sources say.
            if runs {
                self.stop_running();
                self.unlike = true;
            }
        }
        rebuilds
    }

    /// Once interrupted: [`Supervisor::exit`].
    fn exit_if_interrupted(&mut self) {
        if let Some(code) = interrupt::interrupted() {
            self.exit(code);
        }
    }

    /// Stop the program (a stop request, then a kill after the grace period), wait for it,
    /// delete the version executables and exit with `code`.
    fn exit(&mut self, code: i32) -> ! {
        self.give_up_behind();
        self.stop_running();
        for _ in 0..50 {
            match self.versions.as_mut() {
                Some(versions) if versions.pending() => versions.sweep(),
                _ => break,
            }
            std::thread::sleep(POLL);
        }
        if let Some(script) = &self.script {
            script.end();
        }
        std::process::exit(code)
    }
}

/// How to start a JIT host for `args`, with `env` for its program.
pub(super) fn host_launch(args: &DevArgs, env: &[(OsString, OsString)]) -> Result<Launch, String> {
    let program = std::env::current_exe().map_err(|e| format!("cannot locate velt: {e}"))?;
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut env = env.to_vec();
    #[cfg(unix)]
    env.push((
        super::orphan::SUPERVISOR_ENV.into(),
        std::process::id().to_string().into(),
    ));
    Ok(Launch {
        program,
        args: host_args(args),
        env,
        output: None,
        own_group: args.control,
    })
}

/// `--exe`: links the next version where `next` says, given where a build would put it; on failure
/// also gives that path (it may hold partial files).
pub(super) fn build_exe(
    args: &DevArgs,
    env: &[(OsString, OsString)],
    sess: &mut Session,
    manifests: &mut Vec<PathBuf>,
    next: impl FnOnce(&Path) -> PathBuf,
) -> Result<Launch, (BuildError, Option<PathBuf>)> {
    let failed = |e| (BuildError::Failed(e), None);
    let mut opts = build_options(&args.build).map_err(failed)?;
    *manifests = super::packages::edited_manifests(opts.packages.as_ref());
    opts.names_for = crate::commands::names_here(&args.build).map_err(failed)?;
    let target = opts.target();
    opts.cpu = crate::commands::cpu::for_running_here(opts.cpu.take(), &target, opts.release);
    let default = OutputPaths::new(&opts.input, opts.output.as_deref(), Emit::Exe, &target);
    let output = next(&default.executable);
    opts.output = Some(output.clone());
    opts.emit = Emit::Exe;
    // `velt dev --exe` builds what a debugger attaches to.
    opts.debug_vars = true;
    opts.supervised = true;
    match driver::build(sess, &opts) {
        Ok(Artifact::Executable(exe)) => Ok(Launch {
            program: vpm::relpath::absolute(&exe),
            args: args.args.clone(),
            env: env.to_vec(),
            output: Some(output),
            own_group: args.control,
        }),
        Ok(other) => Err((
            BuildError::Ice(format!("dev build produced {other:?}")),
            Some(output),
        )),
        Err(err) => Err((err, Some(output))),
    }
}

/// The next version's output path; `exe`: where a build would put the program.
pub(super) fn next_output(versions: &mut Option<Versions>, exe: &Path) -> PathBuf {
    let versions = versions.get_or_insert_with(|| {
        let stem = exe
            .file_stem()
            .map_or_else(|| "program".into(), |s| s.to_string_lossy().into_owned());
        let dir = exe.parent().unwrap_or(Path::new("."));
        Versions::new(dir.join("dev"), stem)
    });
    versions.next_output()
}

/// How long a host whose reload channel failed gets to finish exiting.
const LOST_HOST_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// What a save that swapped in `functions` functions did. With 0 it says that no function differs from
/// the running one (a comment changed), so that it doesn't read as an edit that was left out.
pub(super) fn swapped(functions: usize) -> String {
    match functions {
        0 => "hot-swapped 0 functions (the code is the same)".into(),
        1 => "hot-swapped 1 function".into(),
        n => format!("hot-swapped {n} functions"),
    }
}

/// Whether one is started with each request after a restart, before anything is known of the change. Not on
/// Windows: there a second host compiling beside the running one slowed its hot swaps about 4× (process
/// creation and the on-access scan).
const AHEAD_AFTER_A_RESTART: bool = !cfg!(windows);

/// Arguments for the JIT host child:
/// `dev --host [<file>] [--locked] [-v | --timings] -- <program args>`.
fn host_args(args: &DevArgs) -> Vec<OsString> {
    let mut out: Vec<OsString> = vec!["dev".into(), "--host".into()];
    if args.control {
        out.push("--control".into());
    }
    out.extend(args.build.input.iter().map(|p| p.into()));
    if args.build.locked {
        out.push("--locked".into());
    }
    if args.build.timings {
        out.push("--timings".into());
    } else if args.build.verbose {
        out.push("-v".into());
    }
    out.push("--".into());
    out.extend(args.args.iter().cloned());
    out
}

/// The input as the builds name it: a host's by an absolute path (`host::at_its_place`), the supervisor's own as
/// it was given.
fn watched_input(args: &DevArgs) -> Option<PathBuf> {
    let input = args.build.input.as_deref()?;
    Some(match args.mode {
        DevMode::Exe => input.to_path_buf(),
        // (Where that can't be told the host says so.)
        DevMode::Jit | DevMode::Host => super::host::place(input).unwrap_or(input.to_path_buf()),
    })
}

#[cfg(test)]
#[path = "supervisor_tests.rs"]
mod tests;
