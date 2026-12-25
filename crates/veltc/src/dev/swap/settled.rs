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

/// Does one of the files seen to change hold another text now than the build of `sess` read?
pub(super) fn torn(sess: &Session, changed: &[PathBuf]) -> bool {
    (sess.sm.files())
        .filter(|(_, f)| !f.is_unread() && changed.contains(&f.path))
        .any(|(_, f)| differs(&f.path, f.text()))
}

/// Before the build of `sess`, which began at `start`, is reported as failed or restarts the
/// program: waits until the files it read have been quiet for [`SETTLE`], then says whether one
/// holds another text than it read, or a source file came beside them (the module a build may
/// have missed).
pub(super) fn unsettled(sess: &Session, start: SystemTime) -> bool {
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
    let rewritten = (files.iter())
        .filter(|f| !f.is_unread() && recent(&f.path))
        .any(|f| differs(&f.path, f.text()));
    // Beside the files that were there when the build began.
    let came = |dir: &&Path| {
        let sources = std::fs::read_dir(dir).into_iter().flatten().flatten();
        (sources.map(|e| e.path()))
            .filter(|p| vpm::sources::is_source_file(p))
            .any(|p| modified(&p).is_some_and(|t| t > start) && !files.iter().any(|f| f.path == p))
    };
    rewritten || dirs.iter().filter(|d| recent(d)).any(came)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn differs(path: &Path, read: &str) -> bool {
    std::fs::read(path).map_or(true, |now| now != read.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::super::{attempt, Carried, Report};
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
        let changed = [path.clone()];
        assert!(!torn(&sess, &changed));
        std::fs::write(&path, "half and half").unwrap();
        assert!(torn(&sess, &changed));
        assert!(!torn(&sess, &[]), "not one seen to change");
    }

    #[test]
    fn a_failure_waits_for_files_written_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let began = SystemTime::now() - Duration::from_secs(1);
        let (sess, path) = read(dir.path(), "half");
        assert!(!unsettled(&sess, began));
        std::fs::write(&path, "half and half").unwrap();
        assert!(unsettled(&sess, began), "written on");
        std::fs::write(&path, "half").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        assert!(!unsettled(&sess, began), "not a source file");
        std::fs::write(dir.path().join("module.velt"), "x").unwrap();
        assert!(unsettled(&sess, began), "the module it missed");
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
        let mut sess = Session::new();
        sess.counted_seed = Some(velt_vir::CountedSeed::default());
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
        let flags = Report {
            verbose: false,
            details: false,
        };
        std::fs::write(&main, read).unwrap();
        let changed = [main.clone()];
        let mut reload = |load: &dyn Fn() -> Result<(), String>| {
            let edited = (&changed[..], false);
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
