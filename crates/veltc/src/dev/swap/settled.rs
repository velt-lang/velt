//! Whether a reload read files that were still being written. The supervisor asks for a reload at
//! the first notice of a change (`watch::FIRST`), when an editor may not be done: a save of more
//! files, a branch switch, a write in two parts. A version made of such files is built again
//! rather than taken in, and an error or a restart, which the user sees or loses the program's
//! state to, waits until the files have been quiet.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::dev::watch::SETTLE;
use crate::driver::Session;

/// How far back a file's time makes it one that may have changed during the build: file times
/// come from a coarser clock than the build's start.
const RECENT: Duration = Duration::from_secs(3);
/// How long [`unsettled`] waits at most: something may write beside the sources all the time.
const LONGEST: Duration = Duration::from_millis(300);

/// Does a file hold another text now than the build of `sess`, which began at `start`, read?
/// Every file it read is asked, not only those seen to change before it: the next file of the
/// same save may have come since.
pub(super) fn torn(sess: &Session, start: SystemTime) -> bool {
    let since = start.checked_sub(RECENT).unwrap_or(start);
    (sess.sm.files())
        .filter(|(_, f)| !f.is_unread() && modified(&f.path).is_some_and(|t| t > since))
        .any(|(_, f)| differs(&f.path, &f.written()))
}

/// Those of the files seen to change that aren't there: deleted, or renamed away for a moment.
pub(super) fn missing(changed: &[PathBuf]) -> Vec<&Path> {
    (changed.iter().map(PathBuf::as_path))
        .filter(|p| !p.exists())
        .collect()
}

/// Before the build of `sess`, which began at `start`, is reported as failed or restarts the
/// program: waits until the files it read have been quiet for [`SETTLE`], and as long since its
/// beginning, then says whether one holds another text than it read, one of the `missing` files is
/// back, or a source file came beside them (the module a build may have missed).
pub(super) fn unsettled(sess: &Session, start: SystemTime, missing: &[&Path]) -> bool {
    if let Some(left) = (start.elapsed().ok()).and_then(|t| SETTLE.checked_sub(t)) {
        std::thread::sleep(left);
    }
    let files: Vec<_> = sess.sm.files().map(|(_, f)| f).collect();
    let dirs: BTreeSet<&Path> = files.iter().filter_map(|f| f.path.parent()).collect();
    let newest = || {
        let times = files.iter().filter_map(|f| modified(&f.path));
        times.chain(dirs.iter().filter_map(|d| modified(d))).max()
    };
    let began = Instant::now();
    while let Some(age) = newest().and_then(|t| SystemTime::now().duration_since(t).ok()) {
        let Some(left) = SETTLE.checked_sub(age).filter(|left| !left.is_zero()) else {
            break;
        };
        if began.elapsed() > LONGEST {
            break;
        }
        std::thread::sleep(left);
    }
    let since = start.checked_sub(RECENT).unwrap_or(start);
    let recent = |p: &Path| modified(p).is_some_and(|t| t > since);
    // Beside the files that were there when the build began.
    let came = |dir: &&Path| {
        let sources = std::fs::read_dir(dir).into_iter().flatten().flatten();
        (sources.map(|e| e.path()))
            .filter(|p| vpm::sources::is_source_file(p))
            .any(|p| modified(&p).is_some_and(|t| t > start) && !files.iter().any(|f| f.path == p))
    };
    torn(sess, start)
        || missing.iter().any(|p| p.exists())
        || dirs.iter().filter(|d| recent(d)).any(came)
}

#[cfg(test)]
thread_local! {
    /// For a test: what to do once the kept check has refused the files a reload read.
    static ON_REFUSED: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

/// The kept check refused what this thread's reload read: does what a test asked for then.
#[cfg(test)]
pub(super) fn refused() {
    if let Some(f) = ON_REFUSED.with(|f| f.borrow_mut().take()) {
        f();
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn differs(path: &Path, read: &str) -> bool {
    std::fs::read(path).map_or(true, |now| now != read.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::super::{attempt, cold_session, Carried, Report};
    use super::*;
    use crate::dev::handover::reload::Reloaded;
    use crate::driver::BuildOptions;
    use velt_codegen_cl::DevSession;

    /// A session that read `text` from a new file `main.velt` in `dir`.
    fn read(dir: &Path, text: &str) -> (Session, PathBuf) {
        let path = dir.join("main.velt");
        std::fs::write(&path, text).unwrap();
        let mut sess = Session::new();
        sess.sm.add(path.clone(), text.to_string());
        (sess, path)
    }

    #[test]
    fn a_file_written_after_it_was_read_is_torn() {
        let dir = tempfile::tempdir().unwrap();
        let (sess, path) = read(dir.path(), "half");
        let now = SystemTime::now();
        assert!(!torn(&sess, now));
        std::fs::write(&path, "half and half").unwrap();
        assert!(torn(&sess, now));
    }

    /// The room a kept build gives a file for edits is not in the file on disk.
    #[test]
    fn a_file_read_with_room_for_edits_is_what_is_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let text = "function f(): number { return 1; }\nfunction main() { console.log(f()); }\n";
        let path = dir.path().join("main.velt");
        std::fs::write(&path, text).unwrap();
        let mut sess = Session::new();
        let id = velt_loader::EditRoom::default().add(&mut sess.sm, &path, text.to_string());
        assert_ne!(sess.sm.get(id).text(), text, "it has room");
        let now = SystemTime::now();
        assert!(!torn(&sess, now));
        let read = crate::dev::read_files(&sess);
        let on_disk = crate::dev::watch::contents_hash(text.as_bytes());
        assert_eq!(read[0].contents, Some(on_disk));
        std::fs::write(&path, text.replace('1', "2")).unwrap();
        assert!(torn(&sess, now));
    }

    #[test]
    fn a_failure_waits_for_files_written_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let began = SystemTime::now() - Duration::from_secs(1);
        let (sess, path) = read(dir.path(), "half");
        assert!(!unsettled(&sess, began, &[]));
        std::fs::write(&path, "half and half").unwrap();
        assert!(unsettled(&sess, began, &[]), "written on");
        std::fs::write(&path, "half").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        assert!(!unsettled(&sess, began, &[]), "not a source file");
        std::fs::write(dir.path().join("module.velt"), "x").unwrap();
        assert!(unsettled(&sess, began, &[]), "the module it missed");
    }

    /// An entry file or an import renamed away and back: nothing in the session names it.
    #[test]
    fn a_missing_file_that_comes_back_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.velt");
        let changed = [path.clone()];
        let gone = missing(&changed);
        assert_eq!(gone, [path.as_path()]);
        let began = SystemTime::now();
        assert!(!unsettled(&Session::new(), began, &gone), "still missing");
        // timing: a failure right after the build's start waits this long for the file.
        assert!(began.elapsed().unwrap() >= SETTLE);
        std::fs::write(&path, "x").unwrap();
        assert!(unsettled(&Session::new(), began, &gone));
        assert!(missing(&changed).is_empty());
    }

    /// A program whose `word` answers `text`.
    fn program(text: &str) -> String {
        format!(
            "function word(): string {{ return \"{text}\"; }}\n\
             async function main() {{ console.log(word()); await sleep(1); }}\n"
        )
    }

    /// A reload that built `read`, while a writer went on to `written` before it was taken in
    /// (`fails`: before it failed): not taken in and not reported. The next try has the rest.
    fn written_during_a_reload(read: &str, written: &str, fails: bool) {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.velt");
        std::fs::write(&main, program("one")).unwrap();
        let opts = BuildOptions {
            input: main.clone(),
            ..BuildOptions::default()
        };
        let flags = Report {
            verbose: false,
            details: false,
            early: true,
        };
        // As `velt dev` builds the first version: like those after it.
        let mut sess = cold_session(
            flags,
            &velt_vir::CountedSeed::default(),
            &Default::default(),
        );
        let first = crate::driver::compile_for_jit(&mut sess, &opts).expect("v1");
        let mut session = DevSession::new(&crate::dev::process_statics::symbol_table());
        session.load(&first).expect("load");
        let mut carried = Carried {
            seed: sess.counted_seed.take(),
            own: None,
            interfaces: None,
            kept: None,
            kept_own: None,
            kept_files: None,
            warm: false,
            warm_reloads: 0,
            kept_lowering: None,
            dev_program: None,
            ahead: Default::default(),
            closures: sess.closures.take().unwrap_or_default(),
        };
        std::fs::write(&main, read).unwrap();
        let mut reload = |load: &dyn Fn() -> Result<(), String>| {
            // Not named by the request: another file of the save came first.
            let edited = (&[][..], false);
            attempt(&mut session, &opts, flags, &mut carried, edited, |_| load())
        };
        let torn = reload(&|| {
            std::fs::write(&main, written).unwrap();
            if fails {
                return Err("no library".into());
            }
            Ok(())
        });
        assert!(torn.is_none(), "{torn:?}");
        let done = reload(&|| Ok(()));
        // Against the first version: the torn one was not swapped in.
        assert!(
            matches!(done, Some(Reloaded::Swapped { functions: 1, .. })),
            "{done:?}"
        );
    }

    #[test]
    fn a_version_read_half_written_is_not_swapped_in() {
        written_during_a_reload(&program("one"), &program("two"), false);
    }

    #[test]
    fn a_failure_of_a_half_written_version_is_not_reported() {
        written_during_a_reload(&program("half"), &program("two"), true);
    }

    const QUIET: Report = Report {
        verbose: false,
        details: false,
        early: true,
    };

    /// The program `text` in a directory of its own, running, with what `velt dev` keeps of it.
    fn kept(text: &str) -> (tempfile::TempDir, BuildOptions, DevSession, Carried) {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("main.velt");
        std::fs::write(&main, text).unwrap();
        let opts = BuildOptions {
            input: main,
            ..BuildOptions::default()
        };
        let mut sess = cold_session(
            QUIET,
            &velt_vir::CountedSeed::default(),
            &Default::default(),
        );
        let first = crate::driver::compile_for_jit(&mut sess, &opts).expect("v1");
        let mut session = DevSession::new(&crate::dev::process_statics::symbol_table());
        session.load(&first).expect("load");
        let own = crate::dev::edits::Snapshot::of_build(&sess, &opts.input);
        let carried = Carried {
            seed: sess.counted_seed.take(),
            own: Some(own.clone()),
            interfaces: sess.interfaces.take(),
            kept: sess.kept.take(),
            kept_own: Some(own),
            kept_files: Some(crate::driver::copy_files(&sess.sm)),
            warm: true,
            warm_reloads: 0,
            kept_lowering: sess.kept_lowering.take(),
            dev_program: Some(first).zip(sess.debug_kept.take()),
            ahead: Default::default(),
            closures: sess.closures.take().unwrap_or_default(),
        };
        (dir, opts, session, carried)
    }

    /// A file read while it is being written, which the kept check refuses, is not built cold: the
    /// reload begins again with the whole file, from what was kept.
    #[test]
    fn a_file_half_written_is_not_built_cold() {
        let (dir, opts, mut session, mut carried) = kept(&program("one"));
        let main = dir.path().join("main.velt");
        let whole = program("two");
        // Another definition: refused.
        std::fs::write(&main, whole.replace("word", "other")).unwrap();
        ON_REFUSED.with(|f| {
            *f.borrow_mut() = Some(Box::new(move || std::fs::write(&main, whole).unwrap()));
        });
        let mut reload = |carried: &mut Carried| {
            attempt(
                &mut session,
                &opts,
                QUIET,
                carried,
                (&[], false),
                |_| Ok(()),
            )
        };
        assert!(reload(&mut carried).is_none());
        ON_REFUSED.with(|f| assert!(f.borrow().is_none(), "the half was read and refused"));
        // A cold build would have replaced what is kept, and be ahead of the running version.
        assert!(carried.ahead.is_none() && carried.dev_program.is_some());
        let done = reload(&mut carried);
        assert!(
            matches!(done, Some(Reloaded::Swapped { functions: 1, .. })),
            "{done:?}"
        );
        assert_eq!(carried.warm_reloads, 1);
    }

    /// A version overtaken by the next save leaves what the warm path keeps: the next save is
    /// checked and lowered from it, and the running program takes in what both changed.
    #[test]
    fn an_overtaken_version_is_kept_for_the_next_save() {
        let text = |f: &str, g: &str, h: &str| {
            format!(
                "function f(n: number): number {{ return {f}; }}\n\
                 function g(): string {{ return \"{g}\"; }}\n\
                 function h(): string {{ return \"{h}\"; }}\n\
                 async function main() {{ console.log(f(1), g(), h()); await sleep(1); }}\n"
            )
        };
        let (dir, opts, mut session, mut carried) = kept(&text("n + 1", "one", "a"));
        let main = dir.path().join("main.velt");
        let mut save = |carried: &mut Carried, now: &str, next: Option<&str>| {
            std::fs::write(&main, now).unwrap();
            attempt(&mut session, &opts, QUIET, carried, (&[], false), |_| {
                if let Some(next) = next {
                    std::fs::write(&main, next).unwrap();
                }
                Ok(())
            })
        };
        // New code, overtaken twice: neither is taken in, and nothing is lost.
        let second = text("n * 2 + 1", "one", "a");
        let third = text("n * 2 + 1", "two", "a");
        let last = text("n * 2 + 1", "two", "b");
        for (now, next) in [(&second, &third), (&third, &last)] {
            assert!(save(&mut carried, now, Some(next)).is_none());
            assert!(!carried.ahead.is_none());
            assert!(carried.dev_program.is_some(), "its code is kept");
            assert!(carried.kept.is_some() && carried.kept_lowering.is_some());
        }
        let done = save(&mut carried, &last, None);
        assert!(
            matches!(done, Some(Reloaded::Swapped { functions: 3, .. })),
            "f, g and h: {done:?}"
        );
        assert!(carried.ahead.is_none());
        assert_eq!(carried.warm_reloads, 3);
        // Other literals alone in the version that runs are shown at once.
        let (now, next) = (text("n * 2 + 1", "x", "b"), text("n * 2 + 1", "y", "b"));
        for (now, next) in [(&now, Some(&*next)), (&next, None)] {
            let done = save(&mut carried, now, next);
            assert!(
                matches!(done, Some(Reloaded::Swapped { functions: 1, .. })),
                "{done:?}"
            );
        }
        assert_eq!(carried.warm_reloads, 5);
    }

    /// A mistake in a body, and what became of the save.
    fn mistaken(flags: Report, now: &str, then: Option<&str>) -> Option<Reloaded> {
        let (dir, opts, mut session, mut carried) = kept(&program("one"));
        let main = dir.path().join("main.velt");
        std::fs::write(&main, now).unwrap();
        if let Some(then) = then {
            // Once the mistake was said.
            super::super::early::AFTER.set(Some((main.clone(), then.to_string())));
        }
        let mut reload = |carried: &mut Carried| {
            attempt(
                &mut session,
                &opts,
                flags,
                carried,
                (&[], false),
                |_| Ok(()),
            )
        };
        let first = reload(&mut carried);
        super::super::early::AFTER.take();
        // The save that mends it is checked from what was kept, whatever became of that one.
        std::fs::write(&main, program("two")).unwrap();
        let done = reload(&mut carried);
        assert!(
            matches!(done, Some(Reloaded::Swapped { functions: 1, .. })),
            "{done:?}"
        );
        assert_eq!(carried.warm_reloads, 1);
        first
    }

    /// A save that comes while the whole program is checked for a mistake already said: the host gives
    /// that check up and is as it was.
    #[test]
    fn a_newer_save_ends_the_check_behind_a_mistake() {
        let wrong = program("one").replace("return \"one\";", "return missing;");
        let first = mistaken(QUIET, &wrong, Some(&program("two")));
        assert_eq!(first, Some(Reloaded::Overtaken));
        let first = mistaken(QUIET, &wrong, None);
        assert!(matches!(first, Some(Reloaded::Failed { .. })), "{first:?}");
    }

    /// A program that started `velt dev` (`--control`) gets every error with the answer, and always an
    /// answer: nothing is said before it, and no newer file ends its build.
    #[test]
    fn a_program_gets_a_mistake_with_the_answer_alone() {
        let wrong = program("one").replace("return \"one\";", "return missing;");
        let flags = Report {
            early: false,
            ..QUIET
        };
        let first = mistaken(flags, &wrong, Some(&program("two")));
        let Some(Reloaded::Failed { diagnostics, .. }) = first else {
            panic!("{first:?}");
        };
        assert!(diagnostics.contains("missing"), "{diagnostics}");
    }

    /// A mistake that was said and that the whole check doesn't find holds nothing up: the version is
    /// taken in.
    #[test]
    fn a_mistake_the_whole_check_does_not_find_is_taken_back() {
        let (dir, opts, mut session, mut carried) = kept(&program("one"));
        let main = dir.path().join("main.velt");
        // Another definition: refused by the kept check, and right.
        let other = format!(
            "{}function other(): number {{ return 1; }}\n",
            program("two")
        );
        std::fs::write(&main, other).unwrap();
        let at = velt_common::Span::new(velt_common::FileId(0), 0, 1);
        super::super::early::PLANTED.set(Some(velt_common::Diagnostic::error("not so", at)));
        let edited = (&[][..], false);
        let done = attempt(&mut session, &opts, QUIET, &mut carried, edited, |_| Ok(()));
        assert!(super::super::early::PLANTED.take().is_none(), "it was said");
        assert!(matches!(done, Some(Reloaded::Swapped { .. })), "{done:?}");
    }
}
