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
        };
        // As `velt dev` builds the first version: like those after it.
        let mut sess = cold_session(flags, &velt_vir::CountedSeed::default());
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
}
