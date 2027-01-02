//! What a reload builds on: what the version before left, whichever process built it.

use std::sync::atomic::Ordering;
use std::time::Instant;

use velt_vir::vir::Program;

use super::ahead::{Ahead, Changed};
use super::behind::{Behind, Ended};
use super::late::{Late, Ready};
use super::{warm_enabled, Report};
use crate::dev::handover::ReadFile;
use crate::dev::kept_start::Keeper;
use crate::dev::told::Told;
use crate::dev::{edits, handed};
use crate::driver::{self, BuildOptions, Session};

/// What a reload takes from the running version, and leaves for the next one.
pub struct Carried {
    /// Lowering's counted types (velt_vir `lower_seeded`).
    pub seed: Option<velt_vir::CountedSeed>,
    /// The running version's assumptions. A version built but never installed
    /// cannot change what arguments older callers might pass.
    pub params: velt_opt::DevParams,
    /// The program's own definitions (`super::edits`): what the next save changed.
    pub own: Option<edits::Snapshot>,
    /// The checked program's interfaces (velt_sema `interface`): a body edit that changes another
    /// function's, or a fact of the whole program, is checked cold.
    pub interfaces: Option<std::sync::Arc<velt_sema::interface::Summary>>,
    /// Old names can come back after a save left them out.
    pub(super) retired: velt_vir::CountedSeed,
    /// The last cold build's kept check (velt_sema `KeptCheck`, dev-warm-front-end.md step 3):
    /// a save that edits function bodies alone is checked from it (`driver::compile_for_jit_warm`).
    pub kept: Option<velt_sema::KeptCheck>,
    /// The program's own definitions when `kept` was made: a warm reload re-checks every body
    /// changed since, not only since the running version.
    pub kept_own: Option<edits::Snapshot>,
    /// The source files of the build that made `kept`.
    pub kept_files: Option<velt_common::SourceMap>,
    /// Whether a save that edits function bodies alone is checked from `kept` ([`warm_enabled`]);
    /// with `-v` a check is kept and measured either way.
    pub warm: bool,
    /// How many saves were checked from `kept`.
    pub warm_reloads: usize,
    /// The last save said something new: what `kept` answers holds for none after it, until it is made
    /// again ([`Self::renew`]).
    pub(super) outdated: bool,
    /// One of those that a save ended.
    pub(super) leaving: driver::Leaving,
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
    /// Likewise the library of std's lasting modules.
    pub lasting: Option<driver::HookLibrary>,
    /// `kept` is of a build that had to compile in what this process has in that library
    /// (`driver::lasting::refused`): a version that goes on from it restarts.
    pub refused: bool,
    /// What the generators read at the last cold check, whose code a warm version keeps.
    pub generators: Vec<String>,
    /// The C libraries it named, likewise: a body that is edited names no other.
    pub c_libs: Vec<String>,
    /// The C libraries the last version called, which are built and open. Their sources are what they were
    /// at the start, or a save restarts the program before it is built (`serve_reloads`).
    pub open_libs: Option<Vec<String>>,
    /// The C headers its constants came from, likewise.
    pub c_inputs: Vec<String>,
    /// Is anything known of the running program but its code? Not of one this process was handed, until
    /// its check is done ([`behind`]).
    pub known: bool,
    /// The program this process was handed was not what its sources give: no version is built on it any
    /// more, and none is handed on.
    pub unlike: bool,
    /// The version the last save restarts into, for the process that will run it.
    pub handed: Option<Vec<u8>>,
    /// The function values that go on with old code.
    pub(super) stale: super::stale::Stale,
    /// `Session::stand_for` of the version the process starts with, until its first swap.
    pub(super) stand_for: Vec<(String, String)>,
    /// The version that runs, for the next start.
    pub keeper: Keeper,
}

/// What a process ends with whose program isn't what its sources give, where nobody hears of it. The supervisor
/// sees a program that ended by itself, as it would with any code but a panic's: it builds at the next save.
const UNHEARD_EXIT: i32 = 70;

/// For tests: a supervisor that hears nothing.
const UNHEARD_ENV: &str = "VELT_DEV_UNHEARD";

/// Tells the supervisor what the check found; is there one that heard it?
pub(super) fn tell(told: &Told) -> bool {
    if std::env::var_os(UNHEARD_ENV).is_some() {
        return false;
    }
    let socket = std::env::var_os(crate::dev::SOCKET_ENV);
    socket.is_some_and(|s| crate::dev::handover::report_told(&s, told).is_ok())
}

impl Carried {
    /// Of the version a process starts with: one that was `handed` to it, or that it `built` itself, with the
    /// program's definitions.
    pub fn of_start(
        handed: Option<&Behind>,
        built: Option<(&mut Session, Option<edits::Snapshot>)>,
    ) -> Carried {
        let mut carried = Carried {
            seed: handed.map(|h| h.seed.clone()),
            params: handed.map(|h| h.params.clone()).unwrap_or_default(),
            own: None,
            interfaces: None,
            retired: Default::default(),
            kept: None,
            kept_own: None,
            kept_files: None,
            warm: warm_enabled(),
            warm_reloads: 0,
            outdated: false,
            leaving: Default::default(),
            kept_lowering: None,
            closures: handed.map(|h| h.closures.clone()).unwrap_or_default(),
            dev_program: None,
            c: false,
            ahead: Default::default(),
            library: handed.and_then(|h| h.library.clone()),
            lasting: handed.and_then(|h| h.lasting.clone()),
            refused: false,
            generators: vec![],
            c_libs: vec![],
            open_libs: None,
            c_inputs: vec![],
            known: handed.is_none(),
            unlike: false,
            handed: None,
            stale: Default::default(),
            stand_for: vec![],
            keeper: Keeper::default(),
        };
        let Some((sess, own)) = built else {
            return carried;
        };
        // (`own`: it was loaded.)
        carried.open_libs = own.is_some().then(|| sess.c_libs.clone());
        carried.seed = sess.counted_seed.take();
        carried.params = sess.dev_params.clone();
        carried.closures = sess.closures.take().unwrap_or_default();
        carried.stand_for = std::mem::take(&mut sess.stand_for);
        carried.interfaces = sess.interfaces.take();
        carried.dev_program = sess.dev_program.take().zip(sess.debug_kept.take());
        if let Some(own) = &own {
            carried.takes_cold(sess, own);
        }
        carried.own = own;
        carried
    }

    pub fn with(self, keeper: Keeper) -> Carried {
        Carried { keeper, ..self }
    }

    /// Writes the version that runs for the next start, once that is due ([`Keeper::due`]).
    pub(super) fn keep(&mut self, flags: Report) {
        // One with std's hooks compiled in is not for the next start, which can take the libraries that are
        // being linked. Where one never comes, this version is kept as it is.
        let lasting = driver::lasting::next_has().filter(|_| self.lasting.is_none());
        let linked = self.library.is_none() && driver::library_is_linked();
        if (linked || lasting == Some(false)) && self.keeper.waits() {
            return;
        }
        let mut keeper = std::mem::take(&mut self.keeper);
        let version = |files: &[ReadFile]| {
            if let Some(why) =
                handed::refused().or(self.unlike.then_some("it is unlike its sources"))
            {
                return Err(why.to_string());
            }
            if self.library.is_none() && driver::library_waits() {
                return Err("std's prebuilt hook library is there now, for the next".into());
            }
            if lasting == Some(true) {
                return Err("the next start has std's lasting modules in their library".into());
            }
            let running = (self.dev_program.as_ref()).filter(|_| self.ahead.is_none());
            let (Some((program, _)), Some(seed)) = (running, &self.seed) else {
                return Err("it isn't held as it runs".into());
            };
            (self.written(program, (seed, &self.params), files))
                .ok_or_else(|| "its definitions aren't known".into())
        };
        keeper.keep(version, flags.verbose);
        self.keeper = keeper;
    }

    /// `program`, a version this process built, for another process.
    fn written(
        &self,
        program: &Program,
        with: (&velt_vir::CountedSeed, &velt_opt::DevParams),
        files: &[ReadFile],
    ) -> Option<Vec<u8>> {
        let own = self.own.as_ref()?.own().cloned().collect();
        let libraries = [&self.library, &self.lasting].map(Option::as_ref);
        let read = [&self.generators, &self.c_libs, &self.c_inputs];
        Some(handed::written(
            program,
            with,
            &self.closures,
            libraries,
            files,
            own,
            read.map(Vec::as_slice),
        ))
    }

    /// Takes what the cold build `sess` keeps for the next version; `own`: the program's definitions.
    pub(super) fn takes_cold(&mut self, sess: &mut Session, own: &edits::Snapshot) {
        self.known = true;
        self.outdated = false;
        self.c = sess.has_c;
        self.library = driver::library_checked();
        self.lasting = driver::lasting::library();
        self.refused = driver::lasting::refused();
        self.generators = sess.read_by_generators();
        self.c_libs = sess.c_libs.clone();
        // The previous version's kept check is dropped first, so the memory said is this one's.
        self.kept = None;
        self.kept = sess.kept.take();
        let headers = self.kept.as_ref().map(|k| k.c_inputs().to_vec());
        self.c_inputs = headers.unwrap_or_default();
        self.kept_own = self.kept.as_ref().map(|_| own.clone());
        self.kept_files = self.kept.as_ref().map(|_| driver::copy_files(&sess.sm));
        self.kept_lowering = sess.kept_lowering.take();
    }

    /// What follows from how the check of the version this process was handed `ended`. `waiting`: a save
    /// came that is not answered yet.
    pub(super) fn checked_behind(&mut self, ended: Ended, verbose: bool, waiting: bool) {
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
            Ended::Elsewhere => say(format_args!(
                "velt dev: the version handed over can't be checked: the program changed its directory or environment"
            )),
            Ended::Superseded(why) => {
                say(format_args!(
                    "velt dev: since the version handed over, {why}"
                ));
                // The watcher may have seen that save before this process was there to be told.
                if !waiting {
                    tell(&Told::Changed);
                }
            }
            Ended::Brought(functions, why, whose) => {
                say(format_args!(
                    "velt dev: the version handed over is brought to what its sources give, in {functions} functions: {why}"
                ));
                crate::dev::told::differed(whose, crate::dev::told::mended(&why));
            }
            Ended::More(why, whose) => {
                // Nothing is known of it but its code, as before the check: the next save is built cold, and
                // compared with what runs by the types that counts.
                say(format_args!(
                    "velt dev: the version handed over is more than its sources give, and goes on; the next save is built from nothing: {why}"
                ));
                crate::dev::told::differed(whose, crate::dev::told::goes_on(&why));
            }
            Ended::Another(why) => {
                self.unlike = true;
                self.keeper.unlike();
                // The supervisor stops this process, builds it again and says so. If it doesn't hear of it, the
                // program doesn't run on either.
                let line = format!("velt dev: {}; it ends", crate::dev::told::unlike(&why));
                if !tell(&Told::Unlike(why)) {
                    crate::style::error(&line);
                    crate::style::flush();
                    std::process::exit(UNHEARD_EXIT);
                }
            }
        }
    }

    /// Writes `program`, the version `sess` built and a restart runs, for the process that will run it.
    pub(super) fn hands(
        &mut self,
        flags: Report,
        program: &Program,
        seed: Option<&velt_vir::CountedSeed>,
        params: &velt_opt::DevParams,
        files: &[ReadFile],
    ) {
        if !flags.hands_over(self) {
            return;
        }
        let start = Instant::now();
        let bytes = seed.and_then(|seed| self.written(program, (seed, params), files));
        let Some(bytes) = bytes else {
            return;
        };
        if flags.verbose {
            crate::style::line(format_args!(
                "velt dev: handed over in {} bytes, written in {} ms",
                bytes.len(),
                start.elapsed().as_millis()
            ));
        }
        self.handed = Some(bytes);
    }

    /// Looks whether function values go on with old code (`stale`), and tells the supervisor; how long until
    /// the next look, if there is one.
    pub(super) fn look(
        &mut self,
        session: &mut Late,
        flags: Report,
    ) -> Option<std::time::Duration> {
        self.stale.next_look()?;
        let session = session.ready();
        let told = (self.stale).look(
            Instant::now(),
            |name| session.living(name),
            session.takes_part(),
        );
        if let Some(mut told) = told {
            if let Told::Stale { reason, program } = &mut told {
                crate::style::line(format_args!(
                    "velt dev: {reason}: the program restarts with the new version"
                ));
                *program = self.running(flags);
            }
            tell(&told);
        }
        self.stale.next_look()
    }

    /// The version that runs, for the process that will run it after this one.
    fn running(&mut self, flags: Report) -> Option<Vec<u8>> {
        let (program, kept) = self.dev_program.take_if(|_| self.ahead.is_none())?;
        let (seed, params) = (self.seed.clone(), self.params.clone());
        let files = std::mem::take(&mut self.stale.files);
        self.hands(flags, &program, seed.as_ref(), &params, &files);
        self.stale.files = files;
        self.dev_program = Some((program, kept));
        self.handed.take()
    }

    /// What the next reload needs and can be made while nobody waits: after the program started
    /// and after each reload was answered.
    /// `waiting`: a save came meanwhile.
    pub(super) fn prepare(&mut self, waiting: &velt_sema::Waiting, verbose: bool) {
        let found = |c: &Carried| c.kept.as_ref()?.has_answers();
        if self.warm {
            let had = found(self).is_some();
            driver::between_saves(
                self.kept.as_mut(),
                self.kept_lowering.as_mut(),
                self.dev_program.as_mut(),
                waiting,
            );
            if let Some(took) = found(self).filter(|_| verbose && !had) {
                crate::style::line(format_args!(
                    "velt dev: the next saves check what they change alone (found in {} ms, around {} saves)",
                    took.time.as_millis(),
                    took.stood
                ));
            }
        }
    }

    /// Makes the check the next reload goes by of the version that runs, where the last save said something new
    /// (`driver::check_again`): what it answers is found after that, as ever ([`Self::prepare`]). One that is
    /// `waiting` ends it, and it begins anew after that one. What it makes is taken only if it is the very program that
    /// runs; else the next saves go on as they did.
    /// Is it another one now?
    pub(super) fn renew(
        &mut self,
        opts: &BuildOptions,
        flags: Report,
        waiting: &velt_sema::Waiting,
    ) -> bool {
        let due = self.outdated && self.warm && self.ahead.is_none() && self.kept.is_some();
        if !due || waiting.load(Ordering::Relaxed) {
            return false;
        }
        let Some(files) = self.kept_files.as_ref().zip(self.kept.as_ref()) else {
            return false;
        };
        let files = driver::files_with_later(files.1, files.0);
        let Some(lowering) = self.kept_lowering.take() else {
            return false;
        };
        let began = Instant::now();
        let mut sess = super::cold_session(flags, &Default::default(), &self.closures);
        (sess.counted_seed, sess.dev_start, sess.looks) = (None, Default::default(), None);
        let mut leaving = std::mem::take(&mut self.leaving);
        let mut own = None;
        let same = |sess: &Session| {
            let now = edits::Snapshot::of_build_after(sess, &opts.input, self.own.as_ref());
            self.is_of(sess, &now)?;
            own = Some(now);
            Ok(())
        };
        let done =
            driver::check_again(sess, opts, &lowering, &files, (waiting, &mut leaving), same);
        (self.leaving, self.kept_lowering) = (leaving, Some(lowering));
        let Some(done) = done else {
            return false;
        };
        self.outdated = false;
        if flags.verbose {
            let took = began.elapsed().as_millis();
            let said = match &done {
                Ok(_) => format!("is of this version now (made in {took} ms)"),
                Err(why) => format!("stays as it was: {why}"),
            };
            crate::style::line(format_args!("velt dev: the kept check {said}"));
        }
        let (Ok(mut sess), Some(own)) = (done, own) else {
            return false;
        };
        // (The one before goes first, for the memory.)
        self.kept = None;
        self.kept = sess.kept.take();
        self.kept_own = Some(own);
        self.kept_files = Some(driver::copy_files(&sess.sm));
        true
    }

    /// Was `sess`, which has the sources `own`, checked with all else that the version that runs was?
    fn is_of(&self, sess: &Session, own: &edits::Snapshot) -> Result<(), String> {
        let headers = sess.kept.as_ref().map(|k| k.c_inputs());
        let both = sess.interfaces.as_ref().zip(self.interfaces.as_ref());
        // (What std's code says of itself alone goes with how much of it each has asked for.)
        let same = both.map(|(is, was)| was.changes(is).iter().all(|c| c.is_undeclared()));
        let holds = [
            (self.own.as_ref() == Some(own), "the files changed"),
            (same.is_some_and(|same| same), "its interfaces are others"),
            (
                (driver::library_checked(), driver::lasting::library())
                    == (self.library.clone(), self.lasting.clone())
                    && driver::lasting::refused() == self.refused,
                "std's hooks are elsewhere",
            ),
            (
                sess.has_c == self.c
                    && sess.c_libs == self.c_libs
                    && headers == Some(&self.c_inputs[..]),
                "its C code is another",
            ),
            (
                sess.read_by_generators() == self.generators,
                "what a generator reads changed",
            ),
        ];
        let found = holds.into_iter().find(|(holds, _)| !holds);
        found.map_or(Ok(()), |(_, why)| Err(why.into()))
    }

    /// The version checked last is not taken in: `changed` is what it changed of the running one, and
    /// `closures` are that one's, whose numbers the next version's keep. The next save changes only some
    /// functions of `built` all the same. Not where that has other closures than the running program,
    /// since one that is put back would be a new one to it, and not without `built` (it takes std's hook
    /// library, `driver::decline_library`): then the next version is checked cold.
    pub(super) fn not_taken(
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
