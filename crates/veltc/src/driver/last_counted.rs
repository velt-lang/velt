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
//! An entry that is missing, damaged or another compiler's costs the passes of a first build.

use velt_build_cache::Key;
use velt_vir::CountedSeed;

use super::{vir_key, BuildOptions, Emit, Session, VirFor};
use crate::build_cache;

/// The build cache's kind of entry.
const KIND: &str = "counted";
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

    /// The entry after this one, of a build that left `seed`.
    fn next(&self, seed: CountedSeed) -> Entry {
        match seed.is_started() {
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
}

impl LastCounted {
    /// For a debug build of an executable with a build cache; `None` for any other. A build that
    /// gives its key (`vir_key`) lowers as if it were the first.
    pub(super) fn of(sess: &Session, opts: &BuildOptions, dest: VirFor) -> Option<LastCounted> {
        let program = dest == VirFor::Link && opts.emit == Emit::Exe && !sess.generator_build;
        if !program || opts.release || sess.counted_seed.is_some() || vir_key::wanted() {
            return None;
        }
        let cache = build_cache::cache()?;
        let input = std::path::absolute(&opts.input).ok()?;
        // Another std is another key. An edit of its files is as one of the program.
        let std_root = velt_loader::std_root().unwrap_or_default();
        let key = Key::of(&[
            build_cache::compiler_identity().hex().as_bytes(),
            opts.target().as_bytes(),
            std_root.as_os_str().as_encoded_bytes(),
            input.as_os_str().as_encoded_bytes(),
        ]);
        let text = cache.get_key(KIND, &key);
        let text = text.and_then(|t| String::from_utf8(t).ok());
        let last = text.and_then(|t| Entry::from_text(&t)).unwrap_or_default();
        // TRIAL: `VELT_START_SETS=a:b` starts from the union of these sets.
        let mut last = last;
        let own = last.is_fit();
        if let Some(files) = std::env::var("VELT_START_SETS").ok().filter(|_| !own) {
            let read = |f: &str| CountedSeed::from_text(&std::fs::read_to_string(f).unwrap()).unwrap();
            let mut sets = files.split(':').map(read);
            let first = sets.next().unwrap();
            let seed = sets.fold(first, |a, b| a.union(&b));
            last = Entry { builds: 1, first: seed.count(), seed };
        }
        Some(LastCounted { key, last })
    }

    /// The types to start from; `None` for a build from nothing.
    pub(super) fn seed(&self) -> Option<&CountedSeed> {
        self.last.is_fit().then_some(&self.last.seed)
    }

    /// Keeps what this build left for the next one.
    pub(super) fn keep(&self, seed: CountedSeed) {
        if let Ok(file) = std::env::var("VELT_KEEP_SET") {
            std::fs::write(file, seed.to_text()).unwrap();
        }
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
