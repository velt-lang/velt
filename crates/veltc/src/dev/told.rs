//! What a host tells its supervisor of the version it was handed, once it has checked it behind the program
//! (`swap/behind.rs`).

use std::sync::{Arc, Mutex, PoisonError};

use super::swap::behind::Whose;

/// What the check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// The sources are other ones than those it was built from.
    Changed,
    /// It isn't what its sources give, and in what.
    Unlike(String),
    /// A swap left function values with their old code, and they stay (`swap/stale.rs`): why the program is
    /// to restart, and the version it runs, for the process that will, if this one hands it over.
    Stale {
        reason: String,
        program: Option<Vec<u8>>,
    },
    /// The last of those has ended.
    NoneLeft,
}

/// The last word of a host, with its process id, until the supervisor looks.
#[derive(Clone, Default)]
pub(super) struct LastWord(Arc<Mutex<Option<(u32, Told)>>>);

/// Whether what a host found starts a rebuild.
#[derive(Default)]
pub(super) struct Answers {
    /// Sources that had changed were built again since the last save. They may be other ones at every look
    /// (a program that writes one as it starts), so that isn't done twice.
    again: bool,
}

impl Answers {
    /// A save came.
    pub fn saved(&mut self) {
        self.again = false;
    }

    /// `runs`: the host that `told` it still does.
    pub fn rebuilds(&mut self, told: &Told, runs: bool) -> bool {
        runs && match told {
            Told::Changed => !std::mem::replace(&mut self.again, true),
            Told::Unlike(_) => true,
            // (`dev/restart_behind.rs`: the program runs on meanwhile.)
            Told::Stale { .. } | Told::NoneLeft => false,
        }
    }
}

impl LastWord {
    pub fn put(&self, host: u32, told: Told) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((host, told));
    }

    pub fn take(&self) -> Option<(u32, Told)> {
        (self.0.lock().unwrap_or_else(PoisonError::into_inner)).take()
    }
}

/// Says that a version that runs on differed from what its sources give, in `whose` code. `own`: what is said
/// where it is the program's own, which is a fault.
pub(super) fn differed(whose: Whose, own: String) {
    match of_difference(whose, own) {
        None => return,
        Some(Said::Warning(line)) => crate::style::warning(&format!("velt dev: {line}")),
        Some(Said::Error(line)) => crate::style::error(&format!("velt dev: {line}")),
    }
    crate::style::flush();
}

#[derive(Debug, PartialEq)]
enum Said {
    Warning(&'static str),
    Error(String),
}

/// What a use of std that was taken out left over is nobody's concern, and no fault.
fn of_difference(whose: Whose, own: String) -> Option<Said> {
    match whose {
        Whose::Std => None,
        Whose::Ran => Some(Said::Warning(stays_as_it_ran())),
        Whose::Own => Some(Said::Error(own)),
    }
}

/// What the user is told of a version that isn't what its sources give, `why` with it.
pub(super) fn unlike(why: &str) -> String {
    format!(
        "the running version did not match its sources (a fault in velt: please report it, with `{why}`)"
    )
}

/// Likewise of one in whose place the program its sources give was taken in.
pub(super) fn mended(why: &str) -> String {
    format!("{}; it is what they give now", unlike(why))
}

/// Of a version whose `main` isn't what its sources give, where the rest was taken in.
fn stays_as_it_ran() -> &'static str {
    "`main` already ran and stays as it was made: a build of its sources gives another"
}

/// Likewise of one that has only more than its sources give, which goes on.
pub(super) fn goes_on(why: &str) -> String {
    format!(
        "{}; it goes on, and the next save is built from nothing",
        unlike(why)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_std_left_over_is_not_said() {
        let of = |whose| of_difference(whose, unlike("why"));
        assert_eq!(of(Whose::Std), None);
        assert_eq!(of(Whose::Ran), Some(Said::Warning(stays_as_it_ran())));
        assert!(
            matches!(of(Whose::Own), Some(Said::Error(line)) if line.contains("a fault in velt"))
        );
    }

    #[test]
    fn sources_that_change_at_every_look_are_built_once_a_save() {
        let mut answers = Answers::default();
        assert!(!answers.rebuilds(&Told::Changed, false));
        assert!(answers.rebuilds(&Told::Changed, true));
        assert!(!answers.rebuilds(&Told::Changed, true));
        answers.saved();
        assert!(answers.rebuilds(&Told::Changed, true));
        // A version that is wrong never runs on.
        for _ in 0..2 {
            assert!(answers.rebuilds(&Told::Unlike("f".into()), true));
        }
    }

    /// The host knows whether it was heard, and with it who it is.
    #[test]
    fn what_is_told_is_answered() {
        use crate::dev::handover::report_told;
        use crate::dev::listeners::{Handover, Report};
        let word = LastWord::default();
        let of = word.clone();
        let dev = Handover::start(None, move |report| {
            if let Report::Told(pid, told) = report {
                of.put(pid.unwrap_or(0), told);
            }
        })
        .unwrap();
        for told in [Told::Changed, Told::Unlike("code\nin f".into())] {
            report_told(dev.name(), &told).unwrap();
            let (host, heard) = word.take().expect("it is there once it is answered");
            assert_eq!(host, std::process::id());
            let one_line = Told::Unlike("code in f".into());
            assert_eq!(
                heard,
                if told == Told::Changed {
                    told
                } else {
                    one_line
                }
            );
        }
        let gone = format!("{}-gone", dev.name().to_string_lossy());
        assert!(report_told(gone.as_ref(), &Told::Changed).is_err());
    }
}
