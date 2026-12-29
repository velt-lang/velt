//! An error a check by units finds after the bodies' check (locks, moves, what is thrown, what
//! crosses to another thread) isn't shown on its word alone. Std's unit was checked before the
//! program, and such a pass, which looks at the whole program, may take something of std's for the
//! program's. So the program is checked once more, whole, and what that check says is said
//! (`sema_stage`). A right program, and one whose errors its own bodies have, is checked once.
//!
//! Where the two differ, the unit was wrong, which `VELT_UNITS_SAY` tells. A debug compiler stops
//! there, so that no test passes with such a fault behind it.

use velt_common::Diagnostic;

use super::{all_std, CheckScope, Session};

/// The errors a check by units ended with, as text: the check again numbers its files anew.
pub(super) struct Doubted {
    errors: Vec<String>,
}

impl Doubted {
    /// The errors since `from`, when the check by units of `scope` that just ended has to be made
    /// again whole for them.
    pub(super) fn of(sess: &Session, scope: &CheckScope, from: usize) -> Option<Doubted> {
        let late = velt_sema::take_late_errors();
        // A check that makes std's unit has no other to take instead.
        if !(late && scope.units && scope.whole.is_some()) || all_std::making() {
            return None;
        }
        Some(Doubted {
            errors: errors(sess, from),
        })
    }

    /// The whole check has ended, with the errors since `from`: does it say the same?
    pub(super) fn settle(self, sess: &mut Session, from: usize) {
        sess.whole_again = Some(self.errors.len());
        let whole = errors(sess, from);
        if whole == self.errors {
            return;
        }
        let list = |errors: &[String]| match errors {
            [] => "no error".to_string(),
            _ => errors.join("; "),
        };
        let what = format!(
            "by std's unit the check says: {}; whole it says: {}",
            list(&self.errors),
            list(&whole)
        );
        if cfg!(debug_assertions) && !velt_sema::late_error_planted() {
            panic!("ICE: {what}");
        }
        velt_sema::units_say(format_args!("{what}"));
    }
}

/// The errors of the session since `from`, by place and message, sorted.
fn errors(sess: &Session, from: usize) -> Vec<String> {
    let said = |d: &Diagnostic| match d.labels.first() {
        Some(l) => {
            let (line, col) = sess.sm.line_col(l.span.file, l.span.lo);
            let path = velt_common::shown::shown(&sess.sm.get(l.span.file).path);
            format!("{path}:{line}:{col}: {}", d.message)
        }
        None => d.message.clone(),
    };
    let since = sess.diagnostics.get(from..).unwrap_or_default();
    let mut out: Vec<String> = since.iter().filter(|d| d.is_error()).map(said).collect();
    out.sort();
    out
}
