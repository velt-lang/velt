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
use ahead::Changed;
pub use behind::Behind;
pub use carried::Carried;
pub(super) use late::made;
use late::{Late, Ready};

use crate::cli::BuildArgs;
use crate::commands::{failure_code, report};
use crate::driver::{self, BuildOptions, Session};

/// For tests: a host with this set crashes when asked to reload, as one whose swap faults
/// would: `segv` by a write to an inaccessible page once the build is done, anything else by an
/// abort at once; with `exit` its program ends while it does, with `stay` the reload never ends, and with
/// `panic` the compiler has an internal error, which the program outlives (`velt dev --control --exe`:
/// each build has one).
pub const CRASH_ON_RELOAD_ENV: &str = "VELT_DEV_CRASH_ON_RELOAD";

/// For tests: the milliseconds a reload waits after each function it puts in place.
const PAUSE_ENV: &str = "VELT_DEV_SWAP_PAUSE";

/// Answer reload requests on `channel` on a background thread for the life of the program;
/// `args` says what to report (`-v`, `--timings`).
pub fn serve_reloads(
    channel: Stream,
    opts: BuildOptions,
    mut session: DevSession,
    mut carried: Carried,
    mut behind: Option<Behind>,
    (args, hands, behind_a_swap): (&BuildArgs, bool, bool),
) {
    let flags = Report {
        verbose: args.verbose,
        details: args.timings,
        hands,
        behind: behind_a_swap,
    };
    let natives = Fingerprint::of(opts.packages.as_ref());
    let locked = args.locked;
    let crash = std::env::var(CRASH_ON_RELOAD_ENV).ok();
    let pause = std::env::var(PAUSE_ENV).ok();
    if let Some(ms) = pause.and_then(|ms| ms.parse().ok()) {
        session.pause_between(std::time::Duration::from_millis(ms));
    }
    let spawned = std::thread::Builder::new()
        .name("velt-dev-reload".into())
        .spawn(move || {
            let requests = Requests::of(Arc::new(channel));
            let left = behind.as_mut().and_then(|b| b.left(&session));
            let mut session = Late::of(session, left, flags.verbose);
            let start = |c: &Carried| c.own.as_ref()?.start(&opts.input);
            let mut ran = start(&carried);
            requests.next();
            if let Some(mut behind) = behind {
                let ended = behind::check(
                    &mut session,
                    &opts,
                    flags,
                    &mut carried,
                    &mut behind,
                    (&requests.judge, &requests.waiting),
                );
                carried.checked_behind(
                    ended,
                    flags.verbose,
                    requests.waiting.load(Ordering::Relaxed),
                );
                ran = start(&carried);
            }
            // Before the bodies are put away, which it reads.
            let keep = |session: &mut Late, carried: &Carried| {
                let running = carried.dev_program.as_ref();
                if let Some((running, _)) = running.filter(|_| carried.ahead.is_none()) {
                    session.ready().keep_running(running);
                }
            };
            keep(&mut session, &carried);
            carried.prepare(&requests.waiting);
            while let Some(changed) = requests.wait(&mut carried, &mut session, flags) {
                step(Step::Started);
                carried.stale.saved();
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
                } else if super::packages::are_others(&opts, locked, &changed) {
                    Reloaded::Restart {
                        reason: "the packages changed".into(),
                        files: vec![],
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
                carried.stale.broken = matches!(reply, Reloaded::Failed { .. });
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
                keep(&mut session, &carried);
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
    /// Each with when it came.
    read: mpsc::Receiver<(Vec<PathBuf>, Instant)>,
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
                    let came = Instant::now();
                    seen.store(true, Ordering::Relaxed);
                    behind::saved(&was, &changed);
                    if give.send((changed, came)).is_err() {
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

    /// The next request; `None` once the supervisor has gone away. Meanwhile it is looked whether function
    /// values go on with old code, as often as that asks for, and when none comes for a while the version
    /// that runs is written for the next start. `-v` says how long one waited for what is made between saves.
    fn wait(
        &self,
        carried: &mut Carried,
        session: &mut Late,
        flags: Report,
    ) -> Option<Vec<PathBuf>> {
        let mut since = Instant::now();
        let request = loop {
            let look = carried.look(session, flags);
            let keep = (carried.keeper.due()).map(|due| due.saturating_sub(since.elapsed()));
            let Some(next) = look.into_iter().chain(keep).min() else {
                break self.read.recv().ok();
            };
            match self.read.recv_timeout(next) {
                Ok(request) => break Some(request),
                Err(mpsc::RecvTimeoutError::Disconnected) => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let due = carried.keeper.due();
            if due.is_some_and(|due| since.elapsed() >= due) {
                carried.keep(flags);
                since = Instant::now();
            }
        };
        self.waiting.store(false, Ordering::Relaxed);
        let (changed, came) = request?;
        let waited = came.elapsed().as_millis();
        if flags.verbose && waited > 0 {
            crate::style::line(format_args!("velt dev: the save waited {waited} ms"));
        }
        Some(changed)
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
    /// The supervisor restarts the program behind a swap that leaves old code in use (`stale`).
    behind: bool,
}

impl Report {
    fn hands_over(&self, carried: &Carried) -> bool {
        self.hands && !carried.unlike && handed::refused().is_none()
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
    sess.looks = super::host::began();
    sess.interfaces = (flags.verbose || warm_enabled()).then(Default::default);
    sess
}

/// What `VELT_DEV_VERIFY=1` says of a warm version that isn't the cold one.
const UNLIKE_COLD: &str = "the warm version is not the cold one";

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
    session: &mut impl Ready,
    opts: &BuildOptions,
    flags: Report,
    carried: &mut Carried,
    changed: &[PathBuf],
) -> Reloaded {
    let open = std::cell::RefCell::new(carried.open_libs.take());
    let load = |sess: &Session| {
        if open.borrow().as_ref() == Some(&sess.c_libs) {
            return Ok(());
        }
        super::native::load_c_libraries(opts, &sess.c_libs)?;
        open.replace(Some(sess.c_libs.clone()));
        Ok(())
    };
    if flags.verbose && !changed.is_empty() {
        let names: Vec<_> = (changed.iter())
            .map(|p| velt_common::shown::shown(p).to_string())
            .collect();
        crate::style::line(format_args!("velt dev: changed: {}", names.join(", ")));
    }
    for again in 0.. {
        // Files that change all the time are taken as they are in the end.
        let last = again == ATTEMPTS;
        if let Some(done) = attempt(session, opts, flags, carried, (changed, last), load) {
            carried.open_libs = open.take();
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
/// Why a version restarts that can't go on with the process's library of std's lasting modules.
const LASTING_CHANGED: &str = "a file of std's lasting modules changed";
/// Why a reload is built again: it takes the hook library, and would restart the program.
const LIBRARY_RESTARTS: &str = "with std's prebuilt hook library the program would restart";

/// How often a reload is built again because its sources changed meanwhile.
const ATTEMPTS: usize = 10;

/// [`reload`] once, with `load` taking in what the new version needs after it built (its C
/// libraries). `None`: it read files that were still being written, or took the hook library where
/// that would restart the program (`driver::decline_library`), and the running program was not
/// touched; never with `last` (the files seen to change, and whether to take them as they are).
fn attempt(
    session: &mut impl Ready,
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
    sess.dev_params = carried.params.clone();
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
            crate::style::line(format_args!(
                "velt dev: only literals and plain expressions changed"
            ));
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
        let aligned = sess.aligned.take();
        if let Some(why) = sess.splice_refused.take() {
            whole = why;
        } else if let (true, Some(Ok(of))) = (sess.show_details, aligned) {
            crate::style::line(format_args!("velt dev: {} numbers are free", of.empty));
        }
        match out {
            Ok(Some(p)) => {
                warm = true;
                carried.warm_reloads += 1;
                program = Some(Ok(p));
                if let (true, Some(Ok(p))) = (compare::verify_enabled(), &program) {
                    let mut cold = cold_session(flags, &running, &carried.closures);
                    cold.dev_params = carried.params.clone();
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
                sess.dev_params = carried.params.clone();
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
    let changed = next.as_ref().and_then(|next| {
        running
            .representation_change(next)
            .or_else(|| running.retired_change(next, &mut carried.retired))
    });
    // What holds the program's state is in the library this process has, and not in a version that had to compile it in.
    // (A warm version goes on from a cold one, which another save may have overtaken.)
    let refused = match warm {
        true => carried.refused,
        false => driver::lasting::refused(),
    };
    let refused = || refused.then(|| LASTING_CHANGED.to_string());
    let changed = changed.or_else(refused);
    let mut edited = vec![];
    let mut left = stale::Left::default();
    if program.is_ok() {
        let own = match snapshot.take().filter(|_| warm) {
            Some(own) => own,
            None => {
                super::edits::Snapshot::of_build_after(&sess, &opts.input, carried.own.as_ref())
            }
        };
        let interfaces = sess.interfaces.take();
        if let Some(closures) = sess.closures.take() {
            if flags.behind {
                left = stale::Left::of(&closures, &sess.sm).counted(session.ready());
            }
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
        let said = lowered(
            &program,
            sess.dev_changed.as_ref().map(|c| &c.functions[..]),
            &whole,
        );
        crate::style::line(format_args!("velt dev: {said}"));
    }
    if changed.is_some() && !last && driver::decline_library() {
        carried.seed = Some(running);
        carried.not_taken(None, &closures, changes);
        return again(verbose, LIBRARY_RESTARTS);
    }
    if let Some(reason) = changed {
        let files = files_read(&sess, opts, carried);
        carried.hands(flags, &program, next.as_ref(), &sess.dev_params, &files);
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
    let session = session.ready();
    let mut steps = vec![];
    // A comparison's cold builds take hundreds of megabytes, more or less of them freed when this is
    // read: the process's memory says nothing of replaced values then.
    if let (false, Some(memory)) = (compare::verify_enabled(), crate::driver::memory::read()) {
        session.memory_is(memory.rss);
    }
    session.retired_bytes_are(carried.retired.retired_bytes());
    session.edited_are(changes.edited.clone());
    let leaves = left.names();
    if verbose && !leaves.is_empty() {
        let names = leaves.join(", ");
        crate::style::line(format_args!(
            "velt dev: values made before keep the code of {names}"
        ));
    }
    // Those that earlier saves left too: code made for them (what the cycle collector asks of an environment) is
    // in the program until all of it is lowered again.
    session.may_leave([carried.stale.names(), leaves].concat());
    session.made_by(left.makers());
    session.stand_for(&std::mem::take(&mut carried.stand_for));
    session.stand_for(&sess.stand_for);
    session.widening(carried.params.widened(&sess.dev_params));
    session.knows(std::mem::take(&mut sess.dev_read));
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
        carried.hands(flags, &program, next.as_ref(), &sess.dev_params, &files);
    }
    if !taken {
        carried.seed = Some(running);
        carried.not_taken(Some((&mut sess, program)), &closures, changes);
    } else {
        carried.seed = next;
        carried.params = sess.dev_params.clone();
        if carried.kept_lowering.is_some() {
            carried.dev_program = sess.debug_kept.take().map(|kept| (program, kept));
        }
    }
    sess.timings.push(("jit", start.elapsed()));
    sess.record_details("jit", &steps);
    report(&sess, verbose);
    // Not before the swap: the new code doesn't wait for it.
    let files = files_read(&sess, opts, carried);
    if taken {
        (carried.keeper).runs(&mut sess, &files, super::kept_start::after_a_save());
        carried.stale.swapped(left, &files);
    }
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
mod carried;
mod compare;
mod late;
mod settled;
mod stale;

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
