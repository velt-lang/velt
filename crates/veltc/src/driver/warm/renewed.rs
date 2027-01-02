//! The check a reload starts from, made again behind the running program (`velt dev`, dev-warm-front-end.md C10).
//! What a kept check answers is of the sources it was made of: once a save says something new, every later one
//! says it too, and goes through all the passes.

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::Duration;

use velt_common::give_up::{until, Token};
use velt_common::SourceMap;
use velt_sema::hir;

use super::super::{
    check_loaded, memory, on_pipeline_thread, std_cache, units_lowering, BuildError, BuildOptions,
    CheckScope, Session, VirFor,
};

/// How often it is looked whether a save came. One that did waits for no more than this.
const LOOKS: Duration = Duration::from_millis(3);

/// A session with the program it checked, or why it has none.
type Checked = (
    Result<(Box<Session>, hir::Program), String>,
    std_cache::LastCheck,
);

/// A check that a save ended, as far as it has to go to drop what it made. No other check may begin before it
/// is gone: some of what one finds of std's libraries is the process's.
#[derive(Default)]
pub struct Leaving(Option<JoinHandle<()>>);

impl Leaving {
    /// Comes back when it is gone.
    pub fn wait(&mut self) {
        if let Some(thread) = self.0.take() {
            // (What it says of a panic it has said.)
            _ = thread.join();
        }
    }
}

/// Checks the program as its files are now in `sess`, whose kept check (`Session::kept`) is then one to go on
/// from, in place of the one `running` was made with: `Err` says why not. It is that program only if it is the very
/// same as the one whose lowering is kept, each definition with its places: only the numbers may be others, and those
/// it is told (`KeptCheck::stands_for`). Nothing is lowered, and `running` stays as it is.
///
/// `files`: those of the version that runs, whose compiled code names them by their ids.
///
/// `waiting`: a save came. This comes back at once then, with `None`, and what was made goes on a thread of its own
/// (`leaving`). It has one core, and that only while nobody else wants it (`velt_common::behind`).
pub fn check_again(
    sess: Session,
    opts: &BuildOptions,
    running: &velt_vir::KeptLowering,
    files: &SourceMap,
    (waiting, leaving): (&velt_sema::Waiting, &mut Leaving),
    same: impl FnOnce(&Session) -> Result<(), String>,
) -> Option<Result<Box<Session>, String>> {
    leaving.wait();
    let (give, done) = mpsc::channel::<Checked>();
    let token = Token::watching(waiting.clone());
    let stop = token.clone();
    let (opts, mut sess) = (opts.clone(), Box::new(sess));
    sess.edit_room = Some(velt_loader::EditRoom::of(files));
    sess.sm = SourceMap::as_in(files);
    let work = move || {
        velt_common::behind::starts(Some(lowest_priority));
        let last = std_cache::LastCheck::now();
        #[cfg(test)]
        for_tests::hold();
        let check = || on_pipeline_thread(&mut sess, |s| Ok(until(&token, || checked(s, &opts))));
        let done = match velt_common::ice::caught(check) {
            Ok(Ok(None)) => None,
            Ok(Ok(Some(Ok(program)))) => Some(Ok((sess, program))),
            Ok(_) => Some(Err("the sources don't check".into())),
            Err(_) => Some(Err("the compiler had an internal error".into())),
        };
        #[cfg(test)]
        for_tests::STOPPED.store(done.is_none(), Ordering::Relaxed);
        // (Where a save came at the very end nobody takes it any more, and it goes here.)
        if let Some(done) = done {
            _ = give.send((done, last));
        }
        // At its height the check takes as much as the one at hand.
        memory::give_back();
    };
    let thread = std::thread::Builder::new()
        .name("velt-dev-renews".into())
        .spawn(work);
    let Ok(thread) = thread else {
        return Some(Err("no thread for it".into()));
    };
    leaving.0 = Some(thread);
    let (checked, last) = loop {
        match done.recv_timeout(LOOKS) {
            Ok(given) => break given,
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if waiting.load(Ordering::Relaxed) => {
                // (The save takes `waiting` back at once, maybe before the check has looked.)
                stop.give_up();
                return None;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    };
    let (sess, mut program) = match checked {
        Ok(checked) => checked,
        Err(why) => return Some(Err(why)),
    };
    let token = Token::watching(waiting.clone());
    let compared = until(&token, || match &sess.kept {
        None => Err("no check was kept".into()),
        Some(kept) => same_files(files, &sess.sm)
            .and_then(|()| same(&sess))
            .and_then(|()| kept.stands_for((running.hir(), running.types()), &mut program)),
    });
    let stays = matches!(compared, Some(Ok(())));
    if stays {
        last.stays();
    }
    leaving.wait();
    let (kept, gone) = match stays {
        true => (Some(sess), None),
        false => (None, Some(sess)),
    };
    let drops = std::thread::Builder::new().name("velt-dev-renews".into());
    leaving.0 = drops.spawn(move || drop((gone, program))).ok();
    compared.map(|done| done.and(kept.ok_or_else(String::new)))
}

/// The files of a version checked from `kept`, whose build had the files `cold_files`, as that numbers them: those,
/// and the ones of std's that reloads were the first to need.
pub fn files_with_later(
    kept: &velt_sema::KeptCheck,
    cold_files: &velt_common::SourceMap,
) -> velt_common::SourceMap {
    let mut files = super::copy_files(cold_files);
    let later = kept.later.borrow();
    let later = later
        .as_ref()
        .and_then(|l| l.downcast_ref::<super::Later>());
    for (_, f) in later.iter().flat_map(|l| l.files.files()) {
        files.add_file(f);
    }
    files
}

/// Has each file of `files` its id in `now`? A file that isn't the program's own, which the saves change, holds what it
/// held, too.
fn same_files(files: &SourceMap, now: &SourceMap) -> Result<(), String> {
    for ((_, was), (_, is)) in files.files().zip(now.files()) {
        velt_common::give_up::point();
        let own = !was.room().is_empty();
        if was.path != is.path || !own && was.written() != is.written() {
            return Err(format!("{} changed", was.path.display()));
        }
    }
    match now.files().count() < files.files().count() {
        true => Err("it has fewer files".into()),
        false => Ok(()),
    }
}

fn checked(sess: &mut Session, opts: &BuildOptions) -> Result<hir::Program, BuildError> {
    let mut scope = CheckScope {
        require_main: true,
        prebuilt: true,
        jit: true,
        ..CheckScope::default()
    };
    // (As `compile_to_vir_linking` does.)
    sess.hooks_ahead = Some(std_cache::Ahead::begin(opts, false));
    let before = sess.diagnostics.len();
    let loaded = units_lowering::load(sess, opts, VirFor::Jit, &mut scope)?;
    if scope.units {
        // (`VELT_UNITS`: what such a check leaves out a lowering would ask for.)
        return Err(BuildError::Failed("it is checked by units".into()));
    }
    let mut checked = check_loaded(sess, opts, &scope, loaded, before)?;
    super::number_closures(sess, &mut checked);
    super::summarize(sess, &checked);
    Ok(checked)
}

/// This thread runs when nothing else would. (Where the system doesn't let it, it runs as any other.)
fn lowest_priority() {
    #[cfg(target_os = "linux")]
    // SAFETY: changes the scheduling of the calling thread alone (Linux takes 0 for that), which ends with the work.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
    }
    #[cfg(target_os = "macos")]
    // SAFETY: as above.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0);
    }
    #[cfg(windows)]
    // SAFETY: as above; the handle is the calling thread's own, which needs no closing.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_LOWEST,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
    }
}

/// A check that begins only once it may, and whether the last one was stopped.
#[cfg(test)]
pub(crate) mod for_tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    pub(crate) static HELD: AtomicBool = AtomicBool::new(false);
    pub(crate) static STOPPED: AtomicBool = AtomicBool::new(false);

    pub(super) fn hold() {
        while HELD.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
    }
}
