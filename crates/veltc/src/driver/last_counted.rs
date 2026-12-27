//! The counted types of a program's last debug build, in the build cache: the next one starts
//! lowering from them (`velt_vir::lower_started`) and then needs one pass over the program, where
//! a first build takes two to five.
//!
//! Nothing is taken out of them: a type that only an earlier version of the program shared stays
//! counted. That is never wrong, but costs some bytes and instructions, so it ends. Lowering gives
//! no types (an empty seed) when the program has left a part of std (velt_vir `lower/boxing/flags.rs`). After
//! [`MOST_BUILDS`] builds that started from another one, the next lowers from nothing; and at once
//! when more is counted than [`MOST_GROWTH`] times what the last build from nothing counted. (That
//! says nothing of what that build itself counted and the program no longer needs: the builds end
//! it.) `velt clean --cache` or `VELT_BUILD_CACHE=off` gives a build from nothing at any time, and
//! `--release` always is one.
//!
//! A program that has no entry to start from starts from what others count that use a package it uses,
//! where there is such a starter: `velt cache warm` leaves one for the server package, of the servers
//! it builds ([`leave_starter`], velt_vir `lower/boxing/seed/starter.rs`). That is a build from nothing
//! for the count above: what the starter has too much is counted for as long as the program is built.
//! A program without a package never looks for one. `VELT_COUNTED_START=<package>` has every build of any
//! program start from that package's (the end-to-end tests compare what the programs do), and `off`
//! none.
//!
//! An entry that is missing, damaged or another compiler's costs the passes of a first build.

use std::path::Path;

use velt_build_cache::Key;
use velt_sema::hir;
use velt_vir::CountedSeed;

use super::{vir_key, BuildOptions, Emit, Session, VirFor};
use crate::build_cache;

/// The build cache's kind of entry.
const KIND: &str = "counted";
/// The kind of a package's starter: its seed as text.
const STARTER: &str = "counted-start";
/// So many builds in a row start from the last one's types.
const MOST_BUILDS: u32 = 50;
/// In percent of what the last build from nothing counted.
const MOST_GROWTH: usize = 110;

/// What the last build of a program left.
#[derive(Debug, Default, PartialEq)]
struct Entry {
    /// How many builds in a row started from another one's types.
    builds: u32,
    /// How many types the last build from nothing counted.
    first: usize,
    seed: CountedSeed,
}

impl Entry {
    fn from_text(text: &str) -> Option<Entry> {
        let (head, seed) = text.split_once('\n')?;
        let (builds, first) = head.split_once(' ')?;
        Some(Entry {
            builds: builds.parse().ok()?,
            first: first.parse().ok()?,
            seed: CountedSeed::from_text(seed)?,
        })
    }

    fn to_text(&self) -> String {
        format!("{} {}\n{}", self.builds, self.first, self.seed.to_text())
    }

    /// Whether the next build starts from it (module docs).
    fn is_fit(&self) -> bool {
        !self.seed.is_empty()
            && self.builds < MOST_BUILDS
            && self.seed.count() * 100 <= self.first * MOST_GROWTH
    }

    /// The entry after this one, of a build that left `seed`. One that started from a package's
    /// starter counts as one from nothing.
    fn next(&self, seed: CountedSeed) -> Entry {
        match seed.is_started() && self.is_fit() {
            true => Entry {
                builds: self.builds + 1,
                first: self.first,
                seed,
            },
            false => Entry {
                builds: 0,
                first: seed.count(),
                seed,
            },
        }
    }
}

/// Where the last build of a program left its counted types, and what they were.
pub(super) struct LastCounted {
    key: Key,
    last: Entry,
    /// What to start from where `last` isn't fit to.
    starter: Option<CountedSeed>,
}

/// The key of what is kept for `what` (a program's file, or a package) in builds for `target`.
fn key(target: &str, what: &[u8]) -> Key {
    // Another std is another key. An edit of its files is as one of the program.
    let std_root = velt_loader::std_root().unwrap_or_default();
    Key::of(&[
        build_cache::compiler_identity().hex().as_bytes(),
        target.as_bytes(),
        std_root.as_os_str().as_encoded_bytes(),
        what,
    ])
}

/// What the last build of the program in `input` left.
fn entry(cache: &velt_build_cache::Cache, key: &Key) -> Option<Entry> {
    let text = String::from_utf8(cache.get_key(KIND, key)?).ok()?;
    Entry::from_text(&text)
}

/// What `VELT_COUNTED_START` says (module docs).
fn asked_start() -> Option<String> {
    std::env::var("VELT_COUNTED_START").ok()
}

/// The starter of `package`.
fn starter_of(cache: &velt_build_cache::Cache, target: &str, package: &str) -> Option<CountedSeed> {
    let text = cache.get_key(STARTER, &key(target, package.as_bytes()))?;
    CountedSeed::from_text(std::str::from_utf8(&text).ok()?)
}

/// The starter of the first package `program` uses that has one.
fn starter_for(
    cache: &velt_build_cache::Cache,
    target: &str,
    program: &hir::Program,
) -> Option<CountedSeed> {
    let packages = velt_vir::packages_of(program);
    (packages.into_iter()).find_map(|p| starter_of(cache, target, p))
}

/// Leaves what the debug builds of `programs` for this machine counted for the first build of any other
/// program that uses `package`. Nothing where none of them left anything.
pub(crate) fn leave_starter(package: &str, programs: &[impl AsRef<Path>]) {
    let Some(cache) = build_cache::cache() else {
        return;
    };
    let target = BuildOptions::default().target();
    let left = programs.iter().filter_map(|p| {
        let input = std::path::absolute(p).ok()?;
        entry(cache, &key(&target, input.as_os_str().as_encoded_bytes()))
    });
    let left: Vec<CountedSeed> = left.map(|e| e.seed).collect();
    let starter = CountedSeed::starter(package, &left);
    if !starter.is_empty() {
        let key = key(&target, package.as_bytes());
        cache.replace_key(STARTER, &key, starter.to_text().as_bytes());
    }
}

impl LastCounted {
    /// For a debug build of an executable with a build cache; `None` for any other. A build that
    /// gives its key (`vir_key`) lowers as if it were the first.
    pub(super) fn of(
        sess: &Session,
        opts: &BuildOptions,
        dest: VirFor,
        program: &hir::Program,
    ) -> Option<LastCounted> {
        let linked = dest == VirFor::Link && opts.emit == Emit::Exe && !sess.generator_build;
        if !linked || opts.release || sess.counted_seed.is_some() || vir_key::wanted() {
            return None;
        }
        let cache = build_cache::cache()?;
        let input = std::path::absolute(&opts.input).ok()?;
        let target = opts.target();
        let key = key(&target, input.as_os_str().as_encoded_bytes());
        let asked = asked_start().filter(|p| p != "off");
        let last = match asked {
            Some(_) => Entry::default(),
            None => entry(cache, &key).unwrap_or_default(),
        };
        let starter = match (last.is_fit(), asked) {
            (true, _) => None,
            (false, Some(package)) => starter_of(cache, &target, &package),
            (false, None) if asked_start().is_some() => None,
            (false, None) => starter_for(cache, &target, program),
        };
        Some(LastCounted { key, last, starter })
    }

    /// The types to start from; `None` for a build from nothing.
    pub(super) fn seed(&self) -> Option<&CountedSeed> {
        match self.last.is_fit() {
            true => Some(&self.last.seed),
            false => self.starter.as_ref(),
        }
    }

    /// Keeps what this build left for the next one.
    pub(super) fn keep(&self, seed: CountedSeed) {
        if let Some(cache) = build_cache::cache() {
            let text = self.last.next(seed).to_text();
            cache.replace_key(KIND, &self.key, text.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A seed that counts `n` classes, of a lowering that started from a seed or not.
    fn seed(n: usize, started: bool) -> CountedSeed {
        CountedSeed::for_test((0..n).map(|i| format!("adt C{i}")), started)
    }

    #[test]
    fn a_build_from_nothing_comes_after_fifty_others() {
        let mut last = Entry::default();
        assert!(!last.is_fit(), "a first build");
        for round in 0..2 {
            last = last.next(seed(100, false));
            for n in 0..MOST_BUILDS {
                assert!(last.is_fit(), "round {round}, build {n}");
                last = last.next(seed(100, true));
            }
            assert!(!last.is_fit(), "round {round}");
        }
    }

    #[test]
    fn a_build_from_nothing_comes_when_much_more_is_counted() {
        let first = Entry::default().next(seed(100, false));
        let grown = first.next(seed(110, true));
        assert!(grown.is_fit());
        // Of the last build from nothing, not of the last build.
        assert!(!grown.next(seed(111, true)).is_fit());
        let fresh = grown.next(seed(111, false));
        assert!(fresh.is_fit() && fresh.next(seed(122, true)).is_fit());
    }

    /// A build from a package's starter says that it started from one.
    #[test]
    fn a_build_from_a_starter_counts_as_one_from_nothing() {
        let first = Entry::default().next(seed(100, true));
        assert_eq!((first.builds, first.first), (0, 100));
        assert!(first.is_fit());
        let mut last = first;
        for _ in 0..MOST_BUILDS {
            assert!(last.is_fit());
            last = last.next(seed(100, true));
        }
        assert!(!last.is_fit());
        assert_eq!(last.next(seed(120, true)).first, 120);
    }

    #[test]
    fn an_entry_is_read_as_written_or_not_at_all() {
        let entry = Entry::default().next(seed(3, false)).next(seed(4, true));
        let text = entry.to_text();
        let read = Entry::from_text(&text).unwrap();
        assert_eq!((read.builds, read.first), (1, 3));
        assert_eq!(read.seed.to_text(), entry.seed.to_text());
        for cut in 0..text.len() - 1 {
            assert_eq!(Entry::from_text(&text[..cut]), None, "{cut}");
        }
        assert_eq!(Entry::from_text(""), None);
        assert!(!Entry::default().next(CountedSeed::default()).is_fit());
    }
}
