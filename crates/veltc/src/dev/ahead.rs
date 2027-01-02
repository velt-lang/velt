//! A version that is built beside the running one, before it is known whether the program restarts
//! (docs/internals/design/hot-reload.md, "Supervisor and host"): when the running host lets one start
//! ([`Word`]), and what such a host may not do.
//!
//! It may be given up at any time, and its program may never run. So until the supervisor lets it go on it
//! starts no process and loads no library ([`refuse`]): nothing of the user's runs for a version nobody
//! sees (a C library's constructor may write a file or take a port), and nothing is left when it ends. Its
//! warnings wait too ([`holds`]). A
//! version that needs one of these ends as one that did not build, and the supervisor builds it as ever.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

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

    /// None may start, for the reason `why`.
    pub fn refused(why: &str) -> Word {
        Word {
            likely: false,
            refused: Some(why.into()),
        }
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
    let took = crate::driver::memory::read().map(|r| r.peak as u64);
    room_for(took).err()
}

/// `took`: what this host took at its most; `None` where the system doesn't say.
fn room_for(took: Option<u64>) -> Result<(), String> {
    let took = took.ok_or("the system does not say how much memory this one took")?;
    crate::driver::units_memory::leaves(took.saturating_mul(2))
}

/// Is this host's version built ahead, and not let go on yet?
static AHEAD: AtomicBool = AtomicBool::new(false);

/// The warnings a version built ahead would have given.
static HELD: Mutex<Vec<String>> = Mutex::new(vec![]);

/// This host's version is built ahead, or, once the supervisor lets it go on, no more: then it gives the
/// warnings it held back.
pub fn set(ahead: bool) {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    AHEAD.store(ahead, Ordering::Release);
    let said = std::mem::take(&mut *held);
    drop(held);
    for warning in said {
        crate::style::warning(&warning);
    }
}

/// Is `warning` held back, as this version may never run? One that doesn't takes it along: whichever is
/// built in its place says it.
pub fn holds(warning: &str) -> bool {
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    let ahead = AHEAD.load(Ordering::Acquire);
    if ahead {
        held.push(warning.into());
    }
    ahead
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
    use super::{no_room, room_for, Word};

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

    /// Where a system says nothing no version ever starts ahead. The figure is in the test's output, which
    /// CI shows (.config/nextest.toml): it differs by machine.
    #[test]
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    fn this_system_says_what_memory_a_version_ahead_has() {
        let (available, refused) = (crate::driver::units_memory::available(), no_room());
        println!("available: {available:?}; none starts ahead: {refused:?}");
        for why in available.err().into_iter().chain(refused) {
            assert!(!why.contains("does not say"), "{why}");
        }
    }

    #[test]
    fn what_is_not_known_starts_none() {
        assert!(room_for(None).unwrap_err().contains("does not say"));
        assert!(room_for(Some(u64::MAX)).is_err());
    }

    #[test]
    fn a_program_with_c_code_has_none_ahead() {
        assert!(Word::of(true, true).refused.is_some());
    }
}
