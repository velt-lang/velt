//! A mistake in a saved body is said at once: the warm check of the running version's facts finds it
//! in a fraction of the time the whole program's check takes, which has to confirm it, as other rounds
//! find more of the program. That one runs behind the message, and says what it finds otherwise; when
//! a newer save comes first, nobody waits for it any more and it is told to stop
//! (velt_common `give_up`).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, SystemTime};

use velt_common::{Diagnostic, SourceMap};

use crate::dev::watch::contents_hash;
use crate::driver::{self, BuildError, BuildOptions, Session};
use velt_vir::vir::Program;

/// How often the check behind a message looks for a newer save.
const LOOK: Duration = Duration::from_millis(100);

/// How many mistakes this process said that the whole check then didn't find.
static UNCONFIRMED: AtomicUsize = AtomicUsize::new(0);

/// A mistake as a reader knows it again: file, line and column, and message.
pub(super) type Mistake = (PathBuf, (usize, usize), String);

pub(super) fn mistake(d: &Diagnostic, sm: &SourceMap) -> Mistake {
    let Some(at) = d.labels.first().map(|l| l.span) else {
        return (PathBuf::new(), (0, 0), d.message.clone());
    };
    let place = sm.line_col(at.file, at.lo);
    (sm.get(at.file).path.clone(), place, d.message.clone())
}

/// Does `found`, an error of the whole check, confirm `said`? Its words can differ: a type is
/// written with what is known of it, and the whole check knows more (`Promise<T, any>` is
/// `Promise<T>` once it is known what rejects).
pub(super) fn confirms(found: &Mistake, said: &Mistake) -> bool {
    found == said || (found.1 != (0, 0) && (&found.0, found.1) == (&said.0, said.1))
}

/// What was said of a save before its whole check.
pub(super) struct Said {
    mistakes: BTreeSet<Mistake>,
    /// The program's files as the save's warm check read them.
    read: Vec<Read>,
}

struct Read {
    path: PathBuf,
    contents: u64,
    /// The file's time when it was last looked at.
    seen: Option<SystemTime>,
}

impl Said {
    /// Prints the errors `sess`'s warm check found in the edited bodies; `None` when it was refused
    /// for something else.
    pub(super) fn of(sess: &mut Session) -> Option<Said> {
        #[cfg(test)]
        sess.warm_errors.extend(PLANTED.take());
        if sess.warm_errors.is_empty() {
            return None;
        }
        let mut mistakes = BTreeSet::new();
        for d in &sess.warm_errors {
            if mistakes.insert(mistake(d, &sess.sm)) {
                eprintln!("{}\n", d.render(&sess.sm).trim_end());
            }
        }
        crate::style::line(format_args!(
            "velt dev: the previous version keeps running; checking the whole program"
        ));
        let own =
            (sess.sm.files()).filter(|(id, f)| !sess.std_files.contains(id) && !f.is_unread());
        #[cfg(test)]
        if let Some((path, text)) = AFTER.take() {
            std::fs::write(path, text).expect("written");
        }
        let read = own.map(|(_, f)| Read {
            contents: contents_hash(f.written().as_bytes()),
            path: f.path.clone(),
            seen: None,
        });
        Some(Said {
            read: read.collect(),
            mistakes,
        })
    }

    /// The whole program checked and lowered by `sess`; `None` when a newer save came first.
    pub(super) fn check_whole(
        &mut self,
        sess: &mut Session,
        opts: &BuildOptions,
    ) -> Option<Result<Program, BuildError>> {
        if self.read.iter_mut().any(Read::is_newer) {
            return None;
        }
        let stop = sess.stop.get_or_insert_default().clone();
        let read = &mut self.read;
        let built = std::thread::scope(|s| {
            let (done, wait) = channel::<()>();
            let look = move || {
                while let Err(RecvTimeoutError::Timeout) = wait.recv_timeout(LOOK) {
                    if read.iter_mut().any(Read::is_newer) {
                        return stop.give_up();
                    }
                }
            };
            // Without the thread the check runs to its end, and what it read is compared then.
            let _ =
                (std::thread::Builder::new().name("velt-dev-newer".into())).spawn_scoped(s, look);
            let built = driver::compile_for_jit(sess, opts);
            drop(done);
            built
        });
        (!sess.is_stopped()).then_some(built)
    }

    /// The whole check has ended, with errors or not (`built`): takes those already said out of
    /// `sess`, and says which of them it doesn't confirm.
    pub(super) fn settle(self, sess: &mut Session, built: bool) {
        if let Some(line) = unconfirmed(self.open(sess), built, &UNCONFIRMED) {
            crate::style::line(format_args!("{line}"));
        }
    }

    /// Takes the errors already said out of `sess`; how many of those said it doesn't confirm.
    fn open(&self, sess: &mut Session) -> usize {
        let sm = &sess.sm;
        let mut open = self.mistakes.clone();
        sess.diagnostics.retain(|d| {
            let m = mistake(d, sm);
            if !d.is_error() {
                return true;
            }
            open.retain(|said| !confirms(&m, said));
            !self.mistakes.contains(&m)
        });
        open.len()
    }
}

/// What `velt dev` says when the whole check didn't find `open` of the mistakes said before it,
/// and `built` the program or not; `so_far` counts them.
fn unconfirmed(open: usize, built: bool, so_far: &AtomicUsize) -> Option<String> {
    if open == 0 {
        return None;
    }
    let all = so_far.fetch_add(open, Ordering::Relaxed) + open;
    let what = match (built, open) {
        (true, _) => "finds no mistake: what was said of this save doesn't hold".to_string(),
        (false, 1) => "doesn't confirm one mistake said above".to_string(),
        (false, n) => format!("doesn't confirm {n} mistakes said above"),
    };
    Some(format!(
        "velt dev: the check of the whole program {what} ({all} so far)"
    ))
}

impl Read {
    /// Does the file hold another text than was read? (Not while it is away: an editor renames.)
    fn is_newer(&mut self) -> bool {
        let time = (std::fs::metadata(&self.path))
            .and_then(|m| m.modified())
            .ok();
        if time.is_none() || time == self.seen {
            return false;
        }
        let Ok(now) = std::fs::read(&self.path) else {
            return false;
        };
        self.seen = time;
        contents_hash(&now) != self.contents
    }
}

#[cfg(test)]
thread_local! {
    /// For a test: a file to write once a mistake was said.
    pub(super) static AFTER: std::cell::RefCell<Option<(PathBuf, String)>> = const { std::cell::RefCell::new(None) };
    /// For a test: an error the next refused reload of this thread has too, which no whole check finds.
    pub(super) static PLANTED: std::cell::RefCell<Option<Diagnostic>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::Span;

    /// The whole check's own errors are left to report, and those said before it aren't said twice.
    #[test]
    fn an_error_said_is_not_said_again() {
        let mut sess = Session::new();
        let file = sess
            .sm
            .add("main.velt", "let a = b;\nlet c = d;\n".to_string());
        let at = |lo: u32| Span::new(file, lo, lo + 1);
        sess.warm_errors = vec![Diagnostic::error("no `b`", at(8))];
        let said = Said::of(&mut sess).expect("an error");
        sess.diagnostics = vec![
            Diagnostic::warning("no `b`", at(8)),
            Diagnostic::error("no `b`", at(8)),
            Diagnostic::error("no `b`", at(19)),
            Diagnostic::error("no `d`", at(19)),
        ];
        said.settle(&mut sess, false);
        let left: Vec<_> = (sess.diagnostics.iter())
            .map(|d| (d.is_error(), d.message.as_str(), d.labels[0].span.lo))
            .collect();
        assert_eq!(
            left,
            [
                (false, "no `b`", 8),
                (true, "no `b`", 19),
                (true, "no `d`", 19)
            ]
        );
    }

    /// An error of the whole check at the same place is the mistake that was said, also in other
    /// words, which are said then; at another place, or a warning, it is not.
    #[test]
    fn an_error_at_the_same_place_confirms_what_was_said() {
        let mut sess = Session::new();
        let file = sess.sm.add("main.velt", "let a = b.c;\n".to_string());
        let at = |lo: u32| Span::new(file, lo, lo + 1);
        let mistake_at = |d: Diagnostic, sess: &Session| mistake(&d, &sess.sm);
        let said = mistake_at(Diagnostic::error("no `c` on `P<T, any>`", at(8)), &sess);
        let found = mistake_at(Diagnostic::error("no `c` on `P<T>`", at(8)), &sess);
        assert!(confirms(&found, &said));
        let elsewhere = mistake_at(Diagnostic::error("no `c` on `P<T>`", at(10)), &sess);
        assert!(!confirms(&elsewhere, &said));

        sess.warm_errors = vec![Diagnostic::error("no `c` on `P<T, any>`", at(8))];
        let said = Said::of(&mut sess).expect("an error");
        sess.diagnostics = vec![Diagnostic::error("no `c` on `P<T>`", at(8))];
        assert_eq!(said.open(&mut sess), 0);
        assert_eq!(sess.diagnostics.len(), 1, "its other words are reported");
        sess.diagnostics = vec![Diagnostic::warning("no `c` on `P<T, any>`", at(8))];
        assert_eq!(said.open(&mut sess), 1, "a warning confirms nothing");
    }

    #[test]
    fn a_file_is_newer_once_it_holds_another_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("main.velt");
        std::fs::write(&path, "one").unwrap();
        let mut read = Read {
            path: path.clone(),
            contents: contents_hash(b"one"),
            seen: None,
        };
        assert!(!read.is_newer());
        std::fs::remove_file(&path).unwrap();
        assert!(!read.is_newer(), "away for a moment");
        std::fs::write(&path, "one").unwrap();
        assert!(!read.is_newer(), "back with the same text");
        std::fs::write(&path, "another").unwrap();
        assert!(read.is_newer());
    }

    #[test]
    fn what_the_whole_check_does_not_find_is_said_and_counted() {
        let so_far = AtomicUsize::new(0);
        assert_eq!(unconfirmed(0, true, &so_far), None);
        let line = unconfirmed(1, true, &so_far).unwrap();
        assert!(line.contains("finds no mistake"), "{line}");
        let line = unconfirmed(2, false, &so_far).unwrap();
        assert!(line.contains("doesn't confirm 2 mistakes"), "{line}");
        assert!(line.ends_with("(3 so far)"), "{line}");
    }
}
