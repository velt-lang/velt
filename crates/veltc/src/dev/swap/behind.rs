//! The check of a version this process was handed (`dev/handed.rs`), made behind the running program: a cold
//! build of its sources, which leaves what a reload builds on, as every cold build does, and must be the
//! very program that runs.
//!
//! Until it is done nothing is known here of the program but its code: a save in that time has no kept
//! check to be checked from. One that changes only bodies waits for it, since the rest of it is never
//! longer than starting again. Any other needs the cold front end anyway, so it stops it and is built at once.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use velt_codegen_cl::{DevSession, Whole};
use velt_vir::vir::Program;

use super::late::Ready;
use super::{cold_session, Carried, Report};
use crate::dev::edits::{self, Snapshot};
use crate::dev::handed::{self, Handed};
use crate::dev::handover::ReadFile;
use crate::driver::{self, BuildOptions, HookLibrary, Session};

/// What this process knows of the version it was handed, whose code it runs.
pub struct Behind {
    pub files: Vec<ReadFile>,
    pub seed: velt_vir::CountedSeed,
    pub params: velt_opt::DevParams,
    pub closures: Arc<velt_sema::ClosureNames>,
    pub library: Option<HookLibrary>,
    pub lasting: Option<HookLibrary>,
    own: Vec<PathBuf>,
    generators: Vec<String>,
    c_libs: Vec<String>,
    c_inputs: Vec<String>,
    /// The program, until the check begins, which needs it by content only.
    program: Option<Program>,
    /// The same by content, from then on.
    running: Option<Whole>,
}

impl Behind {
    /// Of `handed`, whose program is loaded.
    pub fn of(handed: Handed) -> Behind {
        let Handed {
            program,
            seed,
            params,
            closures,
            library,
            lasting,
            files,
            own,
            generators,
            c_libs,
            c_inputs,
        } = handed;
        Behind {
            files,
            seed,
            params,
            closures: Arc::new(closures),
            library,
            lasting,
            own,
            generators,
            c_libs,
            c_inputs,
            program: Some(program),
            running: None,
        }
    }

    /// The program, where `session` has still to make code of it.
    pub(in crate::dev) fn left(&mut self, session: &DevSession) -> Option<Program> {
        self.program.take_if(|_| session.has_rest())
    }

    /// What was read of each file. One that is named twice counts as read where it once was.
    fn known(&self) -> HashMap<&Path, Option<u64>> {
        let mut known = HashMap::new();
        for f in &self.files {
            let read = known.entry(f.path.as_path()).or_insert(f.contents);
            *read = read.or(f.contents);
        }
        known
    }

    /// Why another program in `sess` is no proof of a fault: a file it was built from is gone or holds
    /// something else by now, or only one of the two builds has read it (of most of std none does), so that
    /// whether it changed between them isn't known.
    fn unsure(&self, sess: &Session) -> Option<String> {
        if let Some(f) = self.files.iter().find(|f| !f.is_current()) {
            return Some(format!("{} changed", f.path.display()));
        }
        let known = self.known();
        let mut now = crate::dev::read_files(sess).into_iter();
        let one = |f: &ReadFile| {
            let was = known.get(f.path.as_path()).copied().flatten();
            was.is_some() != f.contents.is_some()
        };
        let one = now.find(one)?;
        Some(format!("{} may have changed", one.path.display()))
    }

    /// Why `sess` built other sources than this version was built from; `None`: what it read is what was read
    /// for that. A file that was saved after it was read is the next save's.
    fn superseded(&self, sess: &Session) -> Option<String> {
        let known = self.known();
        for f in crate::dev::read_files(sess) {
            let path = f.path.display();
            match (known.get(f.path.as_path()), f.contents) {
                // One that is new, and that an import finds before another.
                (None, _) => return Some(format!("it reads {path} too")),
                (Some(Some(was)), Some(is)) if *was != is => {
                    return Some(format!("{path} changed"))
                }
                _ => {}
            }
        }
        if sess.generator_inputs != self.generators {
            return Some("what a generator reads changed".into());
        }
        if !crate::native::c_inputs_hold(&self.c_inputs) {
            return Some("a C header changed".into());
        }
        let libraries = self.library.iter().chain(&self.lasting);
        let entries = libraries.flat_map(|l| &l.entries).cloned();
        driver::library_file_changed(&entries.collect::<Vec<_>>())
            .map(|f| format!("{} changed", f.display()))
    }
}

/// How the check ended.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// It is the program that runs: the next save goes on from it.
    Same,
    /// The sources changed since that program was built: nobody's fault, and a save to be built.
    Superseded(String),
    /// A save that is to be built itself stopped it.
    Stopped,
    /// The program changed its directory or environment, which are the compiler's here: what is built in
    /// them now says nothing of it.
    Elsewhere,
    /// The sources are those of the program that runs, and give another: a fault of the compiler's.
    Another(String),
    /// Likewise, but the program that runs has only more than they give: it counts more types, or has cases for
    /// classes they don't use. Its values and its code agree, so it runs on. The next save is built from nothing.
    More(String),
}

/// Told of a save as soon as it comes ([`saved`]), while the check runs.
pub(super) type Judge = Arc<Mutex<Option<Snapshot>>>;

/// A save changed the files `changed`: does the check go on for it? It stops where the save changes more than
/// bodies of the functions of the program that runs, `was`, and where it may read what was saved.
pub(super) fn saved(was: &Judge, changed: &[PathBuf]) {
    let was = was.lock().unwrap_or_else(|e| e.into_inner());
    let Some(was) = &*was else { return };
    let bodies = velt_common::stop::is_past_reading()
        && !changed.is_empty()
        && now(was, changed).is_some_and(|now| edits::located(was, &now).is_ok());
    if !bodies {
        velt_common::stop::ask(true);
    }
}

/// `was` with the files `changed` as they are now; `None` where one is none of its own.
fn now(was: &Snapshot, changed: &[PathBuf]) -> Option<Snapshot> {
    let mut now = was.clone();
    for path in changed {
        let text = std::fs::read_to_string(path).ok()?;
        now.replace(path, &text)?;
    }
    Some(now)
}

/// Checks the version `behind` tells of, which `session` runs.
pub(super) fn check(
    session: &mut impl Ready,
    opts: &BuildOptions,
    flags: Report,
    carried: &mut Carried,
    behind: &mut Behind,
    (judge, waiting): (&Judge, &velt_sema::Waiting),
) -> Ended {
    behind.running = behind.program.take().map(|p| Whole::of(&p));
    let texts = |p: &PathBuf| Some((p.clone(), std::fs::read_to_string(p).ok()?));
    let texts: Vec<_> = behind.own.iter().filter_map(texts).collect();
    let was = Snapshot::of(texts.iter().map(|(p, t)| (Path::new(p), t.as_str())));
    velt_common::stop::has_read(false);
    *judge.lock().unwrap_or_else(|e| e.into_inner()) = Some(was);
    // One that came before there was somebody to ask.
    if waiting.load(Ordering::Relaxed) {
        *judge.lock().unwrap_or_else(|e| e.into_inner()) = None;
        velt_common::stop::ask(false);
        return Ended::Stopped;
    }
    // The program runs meanwhile: asked again once the sources are built.
    if handed::moved() {
        *judge.lock().unwrap_or_else(|e| e.into_inner()) = None;
        velt_common::stop::ask(false);
        return Ended::Elsewhere;
    }
    let counted = carried.seed.clone().unwrap_or_default();
    let mut sess = cold_session(flags, &counted, &carried.closures);
    sess.dev_params = carried.params.clone();
    let build = || {
        let built = driver::compile_for_jit(&mut sess, opts);
        wait_for_test();
        velt_common::stop::here();
        built
    };
    let built = velt_common::ice::caught(build);
    // No save stops anything from here on.
    *judge.lock().unwrap_or_else(|e| e.into_inner()) = None;
    velt_common::stop::ask(false);
    let built = match built {
        Err(panic) if panic.is::<velt_common::stop::Stopped>() => return Ended::Stopped,
        _ if handed::moved() => return Ended::Elsewhere,
        Ok(built) => built,
        Err(_) => return Ended::Another("the compiler had an internal error".into()),
    };
    if let Some(why) = behind.superseded(&sess) {
        return Ended::Superseded(why);
    }
    if std::env::var_os(BEHIND_AFTER_ENV)
        .is_some_and(|f| std::fs::read(f).is_ok_and(|t| t == b"another"))
    {
        return Ended::Another(format!("asked for by {BEHIND_AFTER_ENV}"));
    }
    // (Its code may still be made, beside this check.)
    behind.running = behind.running.take().or_else(|| session.whole());
    match same(
        session.ready(),
        opts,
        carried,
        behind,
        (&mut sess, built.ok()),
    ) {
        Ok(()) => Ended::Same,
        Err((why, more)) => match behind.unsure(&sess) {
            Some(changed) => Ended::Superseded(changed),
            None if more && !super::compare::verify_enabled() => Ended::More(why),
            None => Ended::Another(why),
        },
    }
}

/// Is `program`, what `sess` built of the sources of the version `behind` tells of, that version? Then the next
/// save goes on from it. `Err`: in what it is another, and whether that program has only more
/// ([`Ended::More`]).
fn same(
    session: &mut DevSession,
    opts: &BuildOptions,
    carried: &mut Carried,
    behind: &mut Behind,
    (sess, program): (&mut Session, Option<Program>),
) -> Result<(), (String, bool)> {
    let otherwise = |why: &str| (why.to_string(), false);
    let program = program.ok_or_else(|| otherwise("its sources don't build"))?;
    let running = (behind.running.take()).ok_or_else(|| otherwise("it was checked before"))?;
    let counted = carried.seed.clone().unwrap_or_default();
    let next = (sess.counted_seed.take()).ok_or_else(|| otherwise("its types were not counted"))?;
    let closures = sess.closures.take();
    // One that counts more types and has the same code is the same: none of its code has a value of them.
    let more = counted.beyond(&next).map_err(|what| {
        let why = format!("other types are counted: {what}");
        (why, false)
    })?;
    // By number: how many each function has had before matters to the closures of a process, which this one
    // started without.
    let Some(closures) = closures.filter(|c| c.has_those_of(&carried.closures)) else {
        return Err(otherwise("its closures have other numbers"));
    };
    if (driver::library_checked(), driver::lasting::library())
        != (behind.library.clone(), behind.lasting.clone())
    {
        return Err(otherwise("std's hooks are elsewhere"));
    }
    if sess.c_libs != behind.c_libs {
        return Err(otherwise("it names other C libraries"));
    }
    if let Err(unlike) = session.is_running(&program, &running) {
        let some = unlike[..unlike.len().min(5)].join(", ");
        let others = match unlike.len() {
            0..=5 => String::new(),
            n => format!(" and {} more", n - 5),
        };
        let counts = more.map_or(String::new(), |what| format!("; {what}"));
        let only_more = running.has_only_more_than(&Whole::of(&program));
        return Err((format!("other code in {some}{others}{counts}"), only_more));
    }
    let own = Snapshot::of_build(sess, &opts.input);
    // One that was handed over is written now; one from disk is there.
    if carried.keeper.is_new() {
        carried
            .keeper
            .runs(sess, &behind.files, std::time::Duration::ZERO);
    }
    carried.takes_cold(sess, &own);
    carried.interfaces = sess.interfaces.take();
    carried.own = Some(own);
    carried.seed = Some(next);
    carried.closures = closures;
    if carried.kept_lowering.is_some() {
        carried.dev_program = sess.debug_kept.take().map(|kept| (program, kept));
    }
    Ok(())
}

/// For tests: the check of a version that was handed over is done once the file this names is there; where
/// that says `another`, it finds another program.
pub const BEHIND_AFTER_ENV: &str = "VELT_DEV_BEHIND_AFTER";

fn wait_for_test() {
    let Some(file) = std::env::var_os(BEHIND_AFTER_ENV) else {
        return;
    };
    crate::style::line(format_args!(
        "velt dev: the check of the version handed over waits"
    ));
    while !Path::new(&file).exists() && !velt_common::stop::asked() {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(test)]
#[path = "behind_tests.rs"]
mod tests;
