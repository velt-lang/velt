//! Versions of compiled functions, kept between builds (#5249): for each function what was asked
//! about the program while it was made, with the answers, and what came out. A build whose program
//! gives the same answers takes the version instead of making the function again.
//!
//! The store knows nothing of what is asked or made: names, questions, answers, facts and code are
//! bytes to it.
//!
//! - A *scope* is everything that is the same for all its versions: the compiler and its settings,
//!   and the sources the functions are from (std's, a package's with what it imports). Its key
//!   ([`Key`]) names its directory below `<layout>/`[`KIND`]`/own`.
//! - A function can have several versions, with different answers. No key finds the right one: a
//!   reader compares the answers of each ([`Kept::versions`], [`Answers::fits`]).
//! - A scope's versions are in a few files that never change (format.rs). A build writes those it
//!   had to make into one file of its own, beside and renamed ([`Writer::write`]), so builds at the
//!   same time each add theirs and a reader takes no lock. The build that finds more than
//!   [`FILES`] makes one of them (merge.rs), leaving out what was not used for longest.
//! - A file's head (all but the code) is read whole and checked; each version's code has its own
//!   checksum and is read when it is asked for ([`Kept::codes`]). A file that is cut short,
//!   damaged, or another scope's is as none. Nothing here fails a build.

use crate::{Cache, Key};

mod format;
mod merge;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub use read::{Answers, Codes, Kept, Outside, Step, VersionId};
pub use write::{Numbered, Pair, Text, Writer};

/// The build cache's kind for them.
pub const KIND: &str = "fn-versions";

/// More files than this in a scope, and the build that finds them merges them.
pub const FILES: usize = 8;

impl Cache {
    /// The versions kept of `scopes`, read now.
    pub fn versions(&self, scopes: &[Key]) -> Kept {
        let own = self.own_dir(KIND);
        let dirs: Vec<_> = (scopes.iter())
            .map(|s| (format::scope_dir(&own, s), *s))
            .collect();
        Kept::open(&dirs)
    }

    /// Keep what `writer` has as versions of `scope`, for the builds after this one: `false` when
    /// there was nothing to keep, or it couldn't be written.
    pub fn keep_versions(&self, scope: &Key, writer: &Writer) -> bool {
        if writer.is_empty() {
            return false;
        }
        let Ok(own) = self.own_dir_for_write(KIND) else {
            return false;
        };
        let dir = format::scope_dir(&own, scope);
        let written = writer.write_into(&dir, scope).is_some();
        merge::merge_if_due(&dir, scope);
        written
    }

    /// How many times this was asked for `scope` before: it counts the builds that ask. Two builds at
    /// once may be given the same number; one that can't be read is 0.
    pub fn count_build(&self, scope: &Key) -> u64 {
        let Ok(own) = self.own_dir_for_write(KIND) else {
            return 0;
        };
        let dir = format::scope_dir(&own, scope);
        let file = dir.join("builds");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let n: u64 = text.trim().parse().unwrap_or(0);
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(file, n.wrapping_add(1).to_string());
        n
    }

    /// Remove the versions of `scope`, which a build couldn't go on with.
    pub fn drop_versions(&self, scope: &Key) {
        for path in read::version_files(&format::scope_dir(&self.own_dir(KIND), scope)) {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Note that `used`, versions of `kept`, were used now. Written at most once per
    /// [`NOTE_EVERY`] for a version, so most builds write nothing. `later`: as many minutes from now
    /// (a test's).
    pub fn note_uses(&self, kept: &Kept, used: &[VersionId], later: u32) {
        let now = crate::minutes(std::time::SystemTime::now()).saturating_add(later);
        for (scope, writer) in kept.uses_to_note(used, now) {
            self.keep_versions(&scope, &writer);
        }
    }
}

/// A version is noted as used when it was last more than this long ago (minutes).
const NOTE_EVERY: u32 = 24 * 60;

/// A version of a function, as a build hands it over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Version<'a> {
    /// Which function: its name and what else tells it from the others of its scope (its type
    /// arguments).
    pub function: &'a [u8],
    /// One for each time the build went through it, in order.
    pub passes: Vec<Pass<'a>>,
    /// What it calls.
    pub calls: Vec<&'a [u8]>,
    pub signature: &'a [u8],
    /// Of an `async` function.
    pub frame: Option<&'a [u8]>,
    /// The compiled code, with all that is needed to define it in an object.
    pub code: &'a [u8],
}

/// What a function asked and told in one pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pass<'a> {
    /// `(question, answer)`, in the order they were asked: a question may only make sense where
    /// those before it have these answers, so they are compared in this order.
    pub asked: Vec<(&'a [u8], &'a [u8])>,
    pub told: Vec<&'a [u8]>,
}
