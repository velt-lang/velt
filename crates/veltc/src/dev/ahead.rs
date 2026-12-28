//! A version that is built beside the running one, before it is known whether the program restarts
//! (docs/internals/design/hot-reload.md, "Supervisor and host"): when the running host lets one start
//! ([`Word`]), and what such a host may not do.
//!
//! It may be given up at any time, and its program may never run. So until the supervisor lets it go on it
//! starts no process and loads no library ([`refuse`]): nothing of the user's runs for a version nobody
//! sees (a C library's constructor may write a file or take a port), and nothing is left when it ends. A
//! version that needs one of these ends as one that did not build, and the supervisor builds it as ever.

use std::sync::atomic::{AtomicBool, Ordering};

/// `off` starts no version ahead; `on` starts them whatever memory is free (tests).
pub const AHEAD_ENV: &str = "VELT_DEV_AHEAD";

/// What the running host says of a save before it builds it.
#[derive(Debug, PartialEq, Eq)]
pub struct Word {
    /// The answer will most likely be a restart (`edits::runs_once`).
    pub likely: bool,
    /// Why no version may start ahead, for the user; `None`: one may.
    pub refused: Option<String>,
}

impl Word {
    /// For a save that restarts the program as `likely` says. `c`: does the running version have C code of its
    /// own or a package's?
    pub fn of(likely: bool, c: bool) -> Word {
        let asked = std::env::var(AHEAD_ENV).ok();
        let refused = match asked.as_deref() {
            Some("off" | "0") => Some(format!("{AHEAD_ENV} is off")),
            _ if c => Some("the program has C code".into()),
            Some("on" | "1") => None,
            _ => no_room(),
        };
        Word { likely, refused }
    }

    /// The line it is sent as.
    pub fn line(&self) -> String {
        let likely = if self.likely { "likely" } else { "unknown" };
        match &self.refused {
            Some(why) => format!("ahead {likely} no {why}\n"),
            None => format!("ahead {likely} yes\n"),
        }
    }

    /// The word a line is; `None` for another line.
    pub fn read(line: &str) -> Option<Word> {
        let (likely, rest) = line.strip_prefix("ahead ")?.split_once(' ')?;
        let refused = match rest.split_once(' ') {
            Some(("no", why)) => Some(why.to_string()),
            None if rest == "yes" => None,
            _ => return None,
        };
        Some(Word {
            likely: likely == "likely",
            refused,
        })
    }
}

/// Why there is no memory for a second host to build beside this one: each takes about what this one took at
/// its most, which has built the program once.
fn no_room() -> Option<String> {
    let needed = crate::driver::memory::read()?.peak as u64 * 2;
    let leaves = crate::driver::units_memory::leaves(needed);
    leaves.err()
}

/// Is this host's version built ahead, and not let go on yet?
static AHEAD: AtomicBool = AtomicBool::new(false);

/// This host's version is built ahead, or, once the supervisor lets it go on, no more.
pub fn set(ahead: bool) {
    AHEAD.store(ahead, Ordering::Release);
}

/// An error for what a version built ahead may not do: `what` it would have done.
pub fn refuse(what: &str) -> Result<(), String> {
    match AHEAD.load(Ordering::Acquire) {
        true => Err(format!("a version built ahead doesn't {what}")),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::Word;

    #[test]
    fn a_word_is_read_as_it_was_sent() {
        for likely in [true, false] {
            for refused in [None, Some("the program has C code".to_string())] {
                let word = Word { likely, refused };
                assert_eq!(Word::read(word.line().trim_end()), Some(word));
            }
        }
        for other in [
            "restart main changed",
            "failed",
            "ahead",
            "ahead likely",
            "ahead likely maybe",
        ] {
            assert_eq!(Word::read(other), None, "{other}");
        }
    }

    #[test]
    fn a_program_with_c_code_has_none_ahead() {
        assert!(Word::of(true, true).refused.is_some());
    }
}
