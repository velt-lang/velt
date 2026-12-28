//! Hot swap in the JIT host (docs/internals/design/hot-reload.md, phase 3): on each `reload` request the
//! host builds the current sources while the program keeps running, and `DevSession::reload`
//! either swaps the changed functions in or says why the program must restart. New calls reach
//! the new code through the trampolines (an HTTP server's next request runs the new handler);
//! a future in flight finishes on the code of the version that started it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use crate::dev::handover::reload::{reply_reload, say_ahead, wait_reload, Reloaded};
use crate::dev::handover::{ReadFile, Stream};
use velt_codegen_cl::{DevSession, Reload};

use super::ahead::Word;
use super::handed;
use super::native::{source_files, Fingerprint};
use ahead::{Ahead, Changed};
pub use behind::Behind;
use behind::Ended;

use crate::cli::BuildArgs;
use crate::commands::{failure_code, report};
use crate::driver::{self, BuildOptions, Session};
use velt_vir::vir::Program;

/// For tests: a host with this set crashes when asked to reload, as one whose swap faults
/// would: `segv` by a write to an inaccessible page once the build is done, anything else by an
/// abort at once; with `exit` its program ends while it does, with `stay` the reload never ends, and with
/// `panic` the compiler has an internal error, which the program outlives (`velt dev --control --exe`:
/// each build has one).
pub const CRASH_ON_RELOAD_ENV: &str = "VELT_DEV_CRASH_ON_RELOAD";

/// Answer reload requests on `channel` on a background thread for the life of the program;
/// `args` says what to report (`-v`, `--timings`).
pub fn serve_reloads(
    channel: Stream,
    opts: BuildOptions,
    mut session: DevSession,
    mut carried: Carried,
    behind: Option<Behind>,
    (args, hands): (&BuildArgs, bool),
) {
    let flags = Report {
        verbose: args.verbose,
        details: args.timings,
        hands,
    };
    let natives = Fingerprint::of(opts.packages.as_ref());
    let crash = std::env::var(CRASH_ON_RELOAD_ENV).ok();
    let spawned = std::thread::Builder::new()
        .name("velt-dev-reload".into())
        .spawn(move || {
            let requests = Requests::of(Arc::new(channel));
            let start = |c: &Carried| c.own.as_ref()?.start(&opts.input);
            let mut ran = start(&carried);
            requests.next();
            if let Some(behind) = behind {
                let ended = behind::check(
                    &mut session,
                    &opts,
                    flags,
                    &mut carried,
                    &behind,
                    (&requests.judge, &requests.waiting),
                );
                carried.checked_behind(
                    ended,
                    flags.verbose,
                    requests.waiting.load(Ordering::Relaxed),
                );
                ran = start(&carried);
            }
            carried.prepare(&requests.waiting);
            while let Some(changed) = requests.wait() {
                step(Step::Started);
                match crash.as_deref() {
                    Some("exit") => super::host::ending(),
                    Some("stay") => {
                        crate::style::line(format_args!("velt dev: a reload that stays"));
                        loop {
                            std::thread::park();
                        }
                    }
                    Some("panic") => panic!("ICE: asked for by {CRASH_ON_RELOAD_ENV}"),
                    Some("segv") => FAULT_IN_SWAP.store(true, Ordering::Relaxed),
                    Some(_) => std::process::abort(),
                    None => {}
                }
                let reply = if Fingerprint::of(opts.packages.as_ref()) != natives {
                    // Native libraries are never swapped (or unloaded): start over.
                    Reloaded::Restart {
                        reason: "a native library changed".into(),
                        files: (source_files(opts.packages.as_ref()).into_iter())
                            .map(Into::into)
                            .collect(),
                    }
                } else {
                    let likely = ran.as_ref().is_some_and(|ran| ran.is_another(&opts.input));
                    let word = match (carried.known, flags.hands_over(&carried)) {
                        (false, _) => Word::refused("nothing is known of the program yet"),
                        (_, true) => Word::refused("a version that restarts is handed over"),
                        _ => Word::of(likely, carried.c),
                    };
                    // A supervisor that has gone away is seen at the reply.
                    let _ = say_ahead(&requests.channel, &word);
                    reload(&mut session, &opts, flags, &mut carried, &changed)
                };
                // (One built and not taken in is `own` too.)
                if matches!(reply, Reloaded::Swapped { .. }) {
                    ran = start(&carried);
                }
                step(Step::Done);
                if super::host::is_ending() {
                    if crash.as_deref() == Some("exit") {
                        std::process::exit(0);
                    }
                    break;
                }
                let program = carried.handed.take();
                if reply_reload(&requests.channel, &reply, program.as_deref()).is_err() {
                    break;
                }
                // The new code runs; what the next save's comparison needs is made while the
                // user edits.
                let running = carried.dev_program.as_ref();
                if let Some((running, _)) = running.filter(|_| carried.ahead.is_none()) {
                    session.keep_running(running);
                }
                requests.next();
                carried.prepare(&requests.waiting);
            }
        });
    if let Err(e) = spawned {
        // Without the thread the supervisor's reload request fails and it restarts instead.
        crate::style::error(&format!("velt dev: cannot start the reload thread: {e}"));
    }
}

/// The reload requests on the channel, read on a thread of their own: so what is made between saves
/// sees that one came, and gives way.
struct Requests {
    channel: Arc<Stream>,
    /// One was read, and not taken yet.
    waiting: velt_sema::Waiting,
    /// Whether a save stops the check of the version this process was handed ([`behind::saved`]).
    judge: behind::Judge,
    /// Asks for the next to be read. Only once the last is answered: on Windows a read of the channel
    /// under way holds up a write of it.
    next: mpsc::Sender<()>,
    read: mpsc::Receiver<Vec<PathBuf>>,
}

impl Requests {
    fn of(channel: Arc<Stream>) -> Requests {
        let (next, asked) = mpsc::channel::<()>();
        let (give, read) = mpsc::channel();
        let waiting = velt_sema::Waiting::default();
        let judge = behind::Judge::default();
        let (from, seen, was) = (channel.clone(), waiting.clone(), judge.clone());
        // Without the thread `wait` gives none, and the supervisor restarts instead.
        let _ = std::thread::Builder::new()
            .name("velt-dev-requests".into())
            .spawn(move || {
                while asked.recv().is_ok() {
                    let Ok(changed) = wait_reload(&from) else {
                        return;
                    };
                    seen.store(true, Ordering::Relaxed);
                    behind::saved(&was, &changed);
                    if give.send(changed).is_err() {
                        return;
                    }
                }
            });
        Requests {
            channel,
            waiting,
            judge,
            next,
            read,
        }
    }

    /// The last request is answered: the next may be read.
    fn next(&self) {
        let _ = self.next.send(());
    }

    /// The next request; `None` once the supervisor has gone away.
    fn wait(&self) -> Option<Vec<PathBuf>> {
        let changed = self.read.recv().ok();
        self.waiting.store(false, Ordering::Relaxed);
        changed
    }
}

/// Set by [`CRASH_ON_RELOAD_ENV`]`=segv`: the swap step faults.
static FAULT_IN_SWAP: AtomicBool = AtomicBool::new(false);

/// Where a reload is, for the crash report of a host that faults (`fault_unix`).
#[derive(Clone, Copy)]
enum Step {
    Started,
    Loading,
    Swapping,
    Done,
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn step(step: Step) {
    #[cfg(unix)]
    {
        use super::fault_unix as fault;
        match step {
            Step::Started => fault::reload_started(),
            Step::Loading => fault::at(fault::Step::Loading),
            Step::Swapping => fault::at(fault::Step::Swapping),
            Step::Done => fault::at(fault::Step::Done),
        }
    }
}

/// What a reload prints about its build.
#[derive(Clone, Copy)]
struct Report {
    /// `-v`: per-stage timings.
    verbose: bool,
    /// `--timings`: each stage's breakdown too.
    details: bool,
    /// A version that restarts the program goes to the process that will run it (`dev/handed.rs`).
    hands: bool,
}

impl Report {
    fn hands_over(&self, carried: &Carried) -> bool {
        self.hands && !carried.unlike && handed::refused(carried.c).is_none()
    }
}

/// What a reload takes from the running version, and leaves for the next one.
pub struct Carried {
    /// Lowering's counted types (velt_vir `lower_seeded`).
    pub seed: Option<velt_vir::CountedSeed>,
    /// The program's own definitions (`super::edits`): what the next save changed.
    pub own: Option<super::edits::Snapshot>,
    /// The checked program's interfaces (velt_sema `interface`): a body edit that changes another
    /// function's, or a fact of the whole program, is checked cold.
    pub interfaces: Option<std::sync::Arc<velt_sema::interface::Summary>>,
    /// The last cold build's kept check (velt_sema `KeptCheck`, dev-warm-front-end.md step 3):
    /// a save that edits function bodies alone is checked from it (`driver::compile_for_jit_warm`).
    pub kept: Option<velt_sema::KeptCheck>,
    /// The program's own definitions when `kept` was made: a warm reload re-checks every body
    /// changed since, not only since the running version.
    pub kept_own: Option<super::edits::Snapshot>,
    /// The source files of the build that made `kept`.
    pub kept_files: Option<velt_common::SourceMap>,
    /// Whether a save that edits function bodies alone is checked from `kept` ([`warm_enabled`]);
    /// with `-v` a check is kept and measured either way.
    pub warm: bool,
    /// How many saves were checked from `kept`.
    pub warm_reloads: usize,
    /// The last version's lowering (velt_vir `KeptLowering`): a warm reload lowers the edited
    /// files' functions into it.
    pub kept_lowering: Option<velt_vir::KeptLowering>,
    /// The numbers of the last version's closures, which the next one's keep.
    pub closures: std::sync::Arc<velt_sema::ClosureNames>,
    /// The last version's optimized program, and what the debug pipeline kept of it: a
    /// splice changes only some of its functions (`driver::Session::dev_program`).
    pub dev_program: Option<(velt_vir::vir::Program, velt_opt::DebugKept)>,
    /// The last version built has C code of its own or a package's (`driver::Session::has_c`).
    pub c: bool,
    /// What the last version changed of the running one, where it was not taken in.
    pub ahead: Ahead,
    /// std's hook library as the last cold check took it, which a warm version keeps.
    pub library: Option<driver::HookLibrary>,
    /// Is anything known of the running program but its code? Not of one this process was handed, until
    /// its check is done ([`behind`]).
    pub known: bool,
    /// The program this process was handed was not what its sources give: no version is built on it any
    /// more, and none is handed on.
    pub unlike: bool,
    /// The version the last save restarts into, for the process that will run it.
    pub handed: Option<Vec<u8>>,
}

impl Carried {
    /// Of the version a process starts with: one that was `handed` to it, or that it `built` itself, with the
    /// program's definitions.
    pub fn of_start(
        handed: Option<&Behind>,
        built: Option<(&mut Session, Option<super::edits::Snapshot>)>,
    ) -> Carried {
        let mut carried = Carried {
            seed: handed.map(|h| h.seed.clone()),
            own: None,
            interfaces: None,
            kept: None,
            kept_own: None,
            kept_files: None,
            warm: warm_enabled(),
            warm_reloads: 0,
            kept_lowering: None,
            closures: handed.map(|h| h.closures.clone()).unwrap_or_default(),
            dev_program: None,
            c: false,
            ahead: Default::default(),
            library: handed.and_then(|h| h.library.clone()),
            known: handed.is_none(),
            unlike: false,
            handed: None,
        };
        let Some((sess, own)) = built else {
            return carried;
        };
        carried.seed = sess.counted_seed.take();
        carried.closures = sess.closures.take().unwrap_or_default();
        carried.interfaces = sess.interfaces.take();
        carried.dev_program = sess.dev_program.take().zip(sess.debug_kept.take());
        if let Some(own) = &own {
            carried.takes_cold(sess, own);
        }
        carried.own = own;
        carried
    }

    /// Takes what the cold build `sess` keeps for the next version; `own`: the program's definitions.
    fn takes_cold(&mut self, sess: &mut Session, own: &super::edits::Snapshot) {
        self.known = true;
        self.c = sess.has_c;
        self.library = driver::library_checked();
        // The previous version's kept check is dropped first, so the memory said is this one's.
        self.kept = None;
        self.kept = sess.kept.take();
        self.kept_own = self.kept.as_ref().map(|_| own.clone());
        self.kept_files = self.kept.as_ref().map(|_| driver::copy_files(&sess.sm));
        self.kept_lowering = sess.kept_lowering.take();
    }

    /// What follows from how the check of the version this process was handed `ended`. `waiting`: a save
    /// came that is not answered yet.
    fn checked_behind(&mut self, ended: Ended, verbose: bool, waiting: bool) {
        let say = |said: std::fmt::Arguments| {
            if verbose {
                crate::style::line(said);
            }
        };
        match ended {
            Ended::Same => {
                say(format_args!("velt dev: the version handed over is checked"));
            }
            Ended::Stopped => say(format_args!(
                "velt dev: the check of the version handed over stopped for a save"
            )),
            Ended::Superseded(why) => {
                say(format_args!(
                    "velt dev: since the version handed over, {why}"
                ));
                // The watcher may have seen that save before this process was there to be told.
                if let (false, Some(socket)) = (waiting, std::env::var_os(crate::dev::SOCKET_ENV)) {
                    let _ = crate::dev::handover::report_changed(&socket);
                }
            }
            Ended::Another(why) => {
                self.unlike = true;
                crate::style::error(&format!(
                    "velt dev: the version that runs {UNLIKE_HANDED}: {why}; the next save is built anew"
                ));
            }
        }
    }

    /// Writes `program`, the version `sess` built and a restart runs, for the process that will run it.
    fn hands(
        &mut self,
        flags: Report,
        sess: &Session,
        program: &Program,
        seed: Option<&velt_vir::CountedSeed>,
        files: &[ReadFile],
    ) {
        if !flags.hands_over(self) {
            return;
        }
        let (Some(seed), Some(own)) = (seed, &self.own) else {
            return;
        };
        let start = Instant::now();
        let own = own.own().cloned().collect();
        let library = self.library.as_ref();
        let bytes = handed::written(sess, program, seed, &self.closures, library, files, own);
        if flags.verbose {
            crate::style::line(format_args!(
                "velt dev: handed over in {} bytes, written in {} ms",
                bytes.len(),
                start.elapsed().as_millis()
            ));
        }
        self.handed = Some(bytes);
    }

    /// What the next reload needs and can be made while nobody waits: after the program started
    /// and after each reload was answered.
    /// `waiting`: a save came meanwhile.
    fn prepare(&mut self, waiting: &velt_sema::Waiting) {
        if self.warm {
            driver::between_saves(self.kept.as_mut(), self.kept_lowering.as_mut(), waiting);
        }
    }

    /// The version checked last is not taken in: `changed` is what it changed of the running one, and
    /// `closures` are that one's, whose numbers the next version's keep. The next save changes only some
    /// functions of `built` all the same. Not where that has other closures than the running program,
    /// since one that is put back would be a new one to it, and not without `built` (it takes std's hook
    /// library, `driver::decline_library`): then the next version is checked cold.
    fn not_taken(
        &mut self,
        built: Option<(&mut Session, Program)>,
        closures: &std::sync::Arc<velt_sema::ClosureNames>,
        changed: Changed,
    ) {
        self.ahead.stays(changed);
        if !self.closures.has_those_of(closures) {
            self.closures = closures.clone();
        } else if let Some((sess, program)) = built {
            self.dev_program = (sess.debug_kept.take())
                .filter(|_| self.kept_lowering.is_some())
                .map(|kept| (program, kept));
            return;
        }
        (self.kept, self.kept_lowering, self.dev_program) = (None, None, None);
    }
}

/// Whether `velt dev` keeps a check to reload body edits from: unless `VELT_DEV_WARM=off` (or
/// `0`) turns it off.
pub fn warm_enabled() -> bool {
    warm_by(std::env::var("VELT_DEV_WARM").ok().as_deref())
}

/// [`warm_enabled`] for a value of the variable.
fn warm_by(value: Option<&str>) -> bool {
    !matches!(value, Some("0" | "off"))
}

/// The session of a version built cold, from the counted types `running` of the version that runs.
fn cold_session(
    flags: Report,
    running: &velt_vir::CountedSeed,
    closures: &std::sync::Arc<velt_sema::ClosureNames>,
) -> Session {
    let mut sess = Session::of_reload();
    sess.show_details = flags.details;
    sess.verbose = flags.verbose;
    sess.counted_seed = Some(running.clone());
    // For the next start: the restart of a version that can't be swapped in is one.
    sess.dev_start = driver::DevStart::Next;
    sess.closures_before = Some(closures.clone());
    sess.keep_check = flags.verbose || warm_enabled();
    sess.keep_lowering = warm_enabled();
    sess.interfaces = (flags.verbose || warm_enabled()).then(Default::default);
    sess
}

/// What `VELT_DEV_VERIFY=1` says of a warm version that isn't the cold one.
const UNLIKE_COLD: &str = "the warm version is not the cold one";
/// What is said of a version that was handed over and isn't what its sources give, always.
const UNLIKE_HANDED: &str = "is not the cold one of its sources";

/// What `-v` says of a kept check: its size, and the process's memory with it kept.
pub fn kept_report(kept: &velt_sema::KeptCheck) -> String {
    let memory = crate::driver::memory::read().map(crate::driver::memory::render);
    format!(
        "kept the check: {} modules, {} definitions{}",
        kept.module_paths().len(),
        kept.definitions(),
        memory.map(|m| format!(" ({m})")).unwrap_or_default()
    )
}

/// Build the current sources and take them into the running program if possible.
/// `carried`: what the running version leaves; a version that represents a value of the running
/// one differently restarts. `changed`: the files seen to change, if known. Sources that were still
/// being written are built again (`settled`).
fn reload(
    session: &mut DevSession,
    opts: &BuildOptions,
    flags: Report,
    carried: &mut Carried,
    changed: &[PathBuf],
) -> Reloaded {
    let load = |sess: &Session| super::native::load_c_libraries(opts, &sess.c_libs);
    if flags.verbose && !changed.is_empty() {
        let names: Vec<_> = changed.iter().map(|p| p.display().to_string()).collect();
        crate::style::line(format_args!("velt dev: changed: {}", names.join(", ")));
    }
    for again in 0.. {
        // Files that change all the time are taken as they are in the end.
        let last = again == ATTEMPTS;
        if let Some(done) = attempt(session, opts, flags, carried, (changed, last), load) {
            return done;
        }
    }
    unreachable!("ICE: the last attempt is always taken")
}

/// No answer yet ([`attempt`]): the reload is built again, and `-v` (`verbose`) says `why`.
fn again(verbose: bool, why: &str) -> Option<Reloaded> {
    if verbose {
        crate::style::line(format_args!("velt dev: {why}: again"));
    }
    None
}

/// Why a reload is built again: a file it read holds another text now.
const CHANGED_MEANWHILE: &str = "the files changed meanwhile";
/// Why a reload is built again: it takes the hook library, and would restart the program.
const LIBRARY_RESTARTS: &str = "with std's prebuilt hook library the program would restart";

/// How often a reload is built again because its sources changed meanwhile.
const ATTEMPTS: usize = 10;

/// [`reload`] once, with `load` taking in what the new version needs after it built (its C
/// libraries). `None`: it read files that were still being written, or took the hook library where
/// that would restart the program (`driver::decline_library`), and the running program was not
/// touched; never with `last` (the files seen to change, and whether to take them as they are).
fn attempt(
    session: &mut DevSession,
    opts: &BuildOptions,
    flags: Report,
    carried: &mut Carried,
    (edited, last): (&[PathBuf], bool),
    load: impl FnOnce(&Session) -> Result<(), String>,
) -> Option<Reloaded> {
    let began = std::time::SystemTime::now();
    let missing = settled::missing(edited);
    let verbose = flags.verbose;
    // The running version's counted types are what live values were made with: they stay the
    // baseline until a version is taken in (swapped in, or restarted into). A version that fails
    // after lowering never ran, so its seed must not become the next comparison's baseline.
    let running = carried.seed.take().unwrap_or_default();
    let closures = carried.closures.clone();
    let mut sess = cold_session(flags, &running, &carried.closures);
    // A save that edits function bodies alone is checked from the kept check; anything else, or
    // anything it refuses, goes through the cold front end (which keeps a new check).
    let mut warm = false;
    let mut program = None;
    let mut snapshot = None;
    // Why every function is lowered again, for `-v`.
    let mut whole = match (carried.warm, &carried.kept) {
        (false, _) => "warm reloads are off (`VELT_DEV_WARM=1`)",
        (true, None) if !carried.known => "nothing was known yet of the version handed over",
        (true, None) => {
            "the last build kept no check (it failed, or a script's variables moved into `main`)"
        }
        (true, Some(_)) => "",
    }
    .to_string();
    // Only the version taken in last is what a splice changes; a cold build keeps none.
    let last_program = carried.dev_program.take();
    let mut unused = None;
    let base = (carried.kept_own.clone()).zip(carried.kept_files.as_ref());
    let kept = carried.kept.take_if(|_| carried.warm);
    if let (Some(kept), Some((base, cold_files))) = (kept, base) {
        sess.kept = Some(kept);
        sess.running = carried.interfaces.clone();
        sess.kept_lowering = carried.kept_lowering.take();
        if let Some((program, kept)) = last_program {
            sess.dev_program = Some(program);
            sess.debug_kept = Some(kept);
        }
        let input = opts.input.clone();
        // The snapshot is taken once: the reload's change detection and the next one's base.
        let taken = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (cell, prev) = (taken.clone(), carried.own.clone());
        let edited = move |s: &Session| {
            let now = super::edits::Snapshot::of_build_after(s, &input, prev.as_ref());
            let found = super::edits::located_since(&base, prev.as_ref(), &now);
            if let Ok(mut cell) = cell.lock() {
                *cell = Some(now);
            }
            found
        };
        let started = Instant::now();
        let out = driver::compile_for_jit_warm(&mut sess, opts, cold_files, edited);
        snapshot = taken.lock().ok().and_then(|mut c| c.take());
        carried.kept = sess.kept.take();
        carried.kept_lowering = sess.kept_lowering.take();
        if verbose && sess.literals_only {
            crate::style::line(format_args!("velt dev: only literals changed"));
        } else if let Some(why) = (carried.kept.as_ref().filter(|_| verbose))
            .and_then(velt_sema::KeptCheck::more_than_literals)
        {
            crate::style::line(format_args!("velt dev: more than literals changed: {why}"));
        }
        // A save that fails before its lowering leaves the last version as it was: the next save
        // still changes only some of its functions. (Lowering takes both.)
        if !matches!(out, Ok(Some(_))) {
            unused = sess.dev_program.take().zip(sess.debug_kept.take());
        }
        if let Some(why) = sess.splice_refused.take() {
            whole = why;
        }
        match out {
            Ok(Some(p)) => {
                warm = true;
                carried.warm_reloads += 1;
                program = Some(Ok(p));
                if let (true, Some(Ok(p))) = (compare::verify_enabled(), &program) {
                    let mut cold = cold_session(flags, &running, &carried.closures);
                    // Names the compiler makes hold offsets, which the room for edits moves.
                    cold.edit_room = Some(velt_loader::EditRoom::of(cold_files));
                    cold.closures_in_place = sess.literals_only;
                    let unlike = compare::verify(opts, &sess, p, &mut cold).err();
                    // The cold build read the files later: they may hold the next save's text.
                    if let Some(unlike) = unlike.filter(|_| !settled::torn(&sess, began)) {
                        let (built, why) = *unlike;
                        // The cold version is the right one: it goes on as if built first.
                        crate::style::error(&format!("velt dev: {UNLIKE_COLD}: {why}"));
                        (warm, sess, program) = (false, cold, Some(built));
                    }
                }
            }
            Ok(None) => {
                // A cold build takes long: not for a file that is being written.
                #[cfg(test)]
                settled::refused();
                if !last && settled::unsettled(&sess, began, &missing) {
                    carried.seed = Some(running);
                    carried.dev_program = unused;
                    return None;
                }
                if verbose {
                    whole = sess.warm_refused.take().unwrap_or_default();
                    crate::style::line(format_args!("velt dev: the cold front end: {whole}"));
                }
                // The cold build starts from a fresh session (its files, diagnostics); its timings
                // say what the warm front end took until it gave up.
                let before = sess.before;
                sess = cold_session(flags, &running, &carried.closures);
                sess.before = before;
                sess.record_time("warm try", started.elapsed());
            }
            Err(e) => program = Some(Err(e)),
        }
    }
    let program = program.unwrap_or_else(|| driver::compile_for_jit(&mut sess, opts));
    let next = sess.counted_seed.take();
    // Values the running code made that the new code would count, free or call differently
    // (a class that is counted in one version only, #2653): only a restart is safe.
    let changed = (next.as_ref()).and_then(|next| running.representation_change(next));
    let mut edited = vec![];
    if program.is_ok() {
        let own = match snapshot.take().filter(|_| warm) {
            Some(own) => own,
            None => {
                super::edits::Snapshot::of_build_after(&sess, &opts.input, carried.own.as_ref())
            }
        };
        let interfaces = sess.interfaces.take();
        if let Some(closures) = sess.closures.take() {
            carried.closures = closures;
        }
        if let Some(before) = &carried.own {
            edited = super::edits::functions(before, &own, &opts.input);
        }
        if let (true, Some(before)) = (verbose, &carried.own) {
            let edit = super::edits::classify(before, &own);
            crate::style::line(format_args!("velt dev: edit: {edit}"));
            if let (Some(a), Some(b)) = (&carried.interfaces, &interfaces) {
                if let Some(said) = super::edits::cutoff(&edit, &a.changes(b)) {
                    crate::style::line(format_args!("velt dev: {said}"));
                }
            }
        }
        if !warm {
            carried.takes_cold(&mut sess, &own);
            if let (true, Some(kept)) = (verbose, &carried.kept) {
                crate::style::line(format_args!("velt dev: {}", kept_report(kept)));
            }
        }
        carried.own = Some(own);
        carried.interfaces = interfaces;
    }
    // What this version changes of the running one, that of versions before it that were not taken
    // in included.
    let ahead = !carried.ahead.is_none();
    let changes = Changed {
        functions: sess.dev_changed.clone(),
        edited,
    };
    let program = match program {
        Ok(p) => {
            let changes = carried.ahead.with(changes);
            step(Step::Loading);
            match load(&sess) {
                Ok(()) => Ok((p, changes)),
                Err(why) => {
                    carried.not_taken(Some((&mut sess, p)), &closures, changes);
                    Err(crate::driver::BuildError::Failed(why))
                }
            }
        }
        Err(err) => {
            carried.dev_program = unused;
            Err(err)
        }
    };
    let (program, changes) = match program {
        Ok(built) => built,
        Err(err) => {
            carried.seed = Some(running);
            if !last && settled::unsettled(&sess, began, &missing) {
                return again(verbose, CHANGED_MEANWHILE);
            }
            report(&sess, verbose);
            failure_code(&err);
            return Some(Reloaded::Failed {
                files: files_read(&sess, opts, carried),
                diagnostics: super::diagnostics(&sess, &err),
            });
        }
    };
    let overtaken = || {
        settled::torn(&sess, began)
            || (changed.is_some() && settled::unsettled(&sess, began, &missing))
    };
    // Other literals in the version that runs are no half of a save: they are shown at once, and
    // the files read tell the supervisor that there is more. So a value that is dragged, a save
    // every few milliseconds, is seen on its way.
    let whole_save = sess.literals_only && !ahead && changed.is_none();
    if !last && !whole_save && overtaken() {
        carried.seed = Some(running);
        carried.not_taken(Some((&mut sess, program)), &closures, changes);
        return again(verbose, CHANGED_MEANWHILE);
    }
    if verbose {
        let said = lowered(&program, sess.dev_changed.as_deref(), &whole);
        crate::style::line(format_args!("velt dev: {said}"));
    }
    if changed.is_some() && !last && driver::decline_library() {
        carried.seed = Some(running);
        carried.not_taken(None, &closures, changes);
        return again(verbose, LIBRARY_RESTARTS);
    }
    if let Some(reason) = changed {
        let files = files_read(&sess, opts, carried);
        carried.hands(flags, &sess, &program, next.as_ref(), &files);
        carried.seed = Some(running);
        carried.not_taken(Some((&mut sess, program)), &closures, changes);
        report(&sess, verbose);
        return Some(Reloaded::Restart { reason, files });
    }
    step(Step::Swapping);
    if FAULT_IN_SWAP.load(Ordering::Relaxed) {
        #[cfg(unix)]
        super::fault_unix::fault();
        #[cfg(not(unix))]
        std::process::abort();
    }
    let start = Instant::now();
    let mut steps = vec![];
    // A comparison's cold builds take hundreds of megabytes, more or less of them freed when this is
    // read: the process's memory says nothing of replaced values then.
    if let (false, Some(memory)) = (compare::verify_enabled(), crate::driver::memory::read()) {
        session.memory_is(memory.rss);
    }
    session.edited_are(changes.edited.clone());
    let outcome = match &changes.functions {
        Some(changed) => session.reload_changed(&program, changed, &mut steps),
        None => session.reload_timed(&program, &mut steps),
    };
    // A restart is decided before anything of the running version is touched.
    let restarts = matches!(outcome, Ok(Reload::Restart(_)));
    if restarts && !last && settled::unsettled(&sess, began, &missing) {
        carried.seed = Some(running);
        carried.not_taken(Some((&mut sess, program)), &closures, changes);
        return again(verbose, CHANGED_MEANWHILE);
    }
    if restarts && !last && driver::decline_library() {
        carried.seed = Some(running);
        carried.not_taken(None, &closures, changes);
        return again(verbose, LIBRARY_RESTARTS);
    }
    // A warm one has std's modules where the check it builds on has them.
    if !warm && matches!(outcome, Ok(Reload::Swapped { .. })) {
        driver::library_runs();
    }
    let taken = matches!(outcome, Ok(Reload::Swapped { .. }));
    if verbose && !session.made_again().is_empty() {
        let names = session.made_again();
        let some = names[..names.len().min(5)].join(", ");
        let more = match names.len() {
            0..=5 => String::new(),
            n => format!(" and {} more", n - 5),
        };
        crate::style::line(format_args!("velt dev: made again: {some}{more}"));
    }
    // The hook library's calls out reach the swapped-in version (`calls_out.rs`).
    crate::dev::calls_out::reloaded(session, &outcome);
    // The version taken in is what the next splice changes. After a restart that was refused the program
    // may go on: its new host fails to build.
    if restarts {
        let files = files_read(&sess, opts, carried);
        carried.hands(flags, &sess, &program, next.as_ref(), &files);
    }
    if !taken {
        carried.seed = Some(running);
        carried.not_taken(Some((&mut sess, program)), &closures, changes);
    } else {
        carried.seed = next;
        if carried.kept_lowering.is_some() {
            carried.dev_program = sess.debug_kept.take().map(|kept| (program, kept));
        }
    }
    sess.timings.push(("jit", start.elapsed()));
    sess.record_details("jit", &steps);
    report(&sess, verbose);
    // Not before the swap: the new code doesn't wait for it.
    let files = files_read(&sess, opts, carried);
    Some(match outcome {
        Ok(Reload::Swapped { functions }) => Reloaded::Swapped { functions, files },
        Ok(Reload::Restart(reason)) => Reloaded::Restart { reason, files },
        Err(e) => Reloaded::Restart {
            reason: format!("code generation failed: {e}"),
            files,
        },
    })
}

mod ahead;
mod behind;
mod compare;
mod settled;

/// What `-v` says of the functions of `program` a save lowered again: those a splice `changed`,
/// the first by name, or all of them and why (`whole`).
fn lowered(program: &velt_vir::vir::Program, changed: Option<&[usize]>, whole: &str) -> String {
    const SHOWN: usize = 5;
    let all = program.funcs.len();
    let Some(changed) = changed else {
        return format!("lowered all {all} functions again: {whole}");
    };
    let mut names: Vec<String> = (changed.iter().filter_map(|&i| program.funcs.get(i)))
        .take(SHOWN)
        .map(|f| velt_vir::mangle::demangle(&f.symbol))
        .collect();
    if changed.len() > SHOWN {
        names.push("...".into());
    }
    format!(
        "lowered {} of {all} functions again: {}",
        changed.len(),
        names.join(", ")
    )
}

/// The files the build of `sess` read, for the supervisor to watch, and those of the hook library
/// that the check the next reload starts from has: this build may have failed before it looked at
/// them.
fn files_read(sess: &Session, opts: &BuildOptions, carried: &Carried) -> Vec<ReadFile> {
    let mut files = super::read_files(sess);
    let named = source_files(opts.packages.as_ref()).into_iter();
    files.extend(named.map(Into::into));
    let mut library = crate::driver::prebuilt_library_entries();
    library.extend(carried.kept.iter().flat_map(|k| k.library_files.clone()));
    library.sort_unstable();
    library.dedup();
    let library = crate::driver::prebuilt_library_files(&library).into_iter();
    files.extend(library.map(Into::into));
    files
}

/// For tests: [`attempt`] of sources that nobody writes meanwhile.
#[cfg(test)]
fn reload_with(
    session: &mut DevSession,
    opts: &BuildOptions,
    flags: Report,
    carried: &mut Carried,
    load: impl FnOnce(&Session) -> Result<(), String>,
) -> Reloaded {
    attempt(session, opts, flags, carried, (&[], false), load).expect("the sources are written")
}

#[cfg(test)]
mod std_use_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod warm_harness;
#[cfg(test)]
mod warm_tests;
