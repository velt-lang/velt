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
//! it.) And an entry that names a part of std the program doesn't use now is no start for it: the check
//! left that part's code out, which lowering would build. `velt clean --cache` or `VELT_BUILD_CACHE=off`
//! gives a build from nothing at any time, and `--release` always is one.
//!
//! An entry is of the program in one place: its file's path. A program that has none starts from the entry
//! of the last build of the same program anywhere else ([`Named`]: the package's name and the file in it), as
//! a repository has several checkouts, and a new one took all the passes of a first build. It may be of
//! another version, or of another program with the same name, so it is taken as one of the starters below:
//! only where it names no part of std the program doesn't use, and what it has too much isn't left for the
//! next build.
//!
//! A program that has no such entry either starts from what others count that use a package it uses,
//! where there is such a starter: `velt cache warm-packages` leaves two for a package ([`leave_starter`],
//! [`Start`], velt_vir `lower/boxing/seed/starter.rs`), of the programs the compiler makes up from what the
//! package exports. That counts as a build from
//! nothing: what the starter has too much is not left for the next one, but for a type that only its
//! being counted has shared.
//! A program without a package never looks for one. `VELT_COUNTED_START=<package>` has every build of any
//! program start from that package's (to compare what the programs do), and `off` from nothing.
//!
//! `velt dev` has an entry of its own, which each lowering of the whole program leaves: the first
//! version starts from it, and so does the one a restart begins with, a new process. It lowers more
//! than a build does (every table keeps every entry, for the versions after it), so it counts more, and
//! a build that started from its types would be larger than one from its own. The other way round
//! costs a pass at most: without an entry to start from, `velt dev` starts from the last build's.
//!
//! An entry that is missing, damaged or another compiler's costs the passes of a first build.

use std::borrow::Cow;
use std::path::Path;

use velt_build_cache::Key;
use velt_sema::hir;
use velt_vir::CountedSeed;

use super::{vir_key, BuildOptions, DevStart, Emit, Session, VirFor};
use crate::build_cache;

/// The build cache's kind of entry.
const KIND: &str = "counted";
/// The kind of a package's starter: its seed as text.
const STARTER: &str = "counted-start";
/// The kind that says which entry a program's last build anywhere left: that entry's key ([`Named`]).
const LATEST: &str = "counted-latest";
/// The variable that says what a build starts from (module docs).
pub(crate) const COUNTED_START: &str = "VELT_COUNTED_START";
/// So many builds in a row start from the last one's types.
const MOST_BUILDS: u32 = 50;
/// In percent of what the last build from nothing counted.
const MOST_GROWTH: usize = 110;

/// What the last build of a program left.
#[derive(Clone, Debug, Default, PartialEq)]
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
            false => Entry::first(seed),
        }
    }

    /// The entry of a build that started from none of the program's own.
    fn first(seed: CountedSeed) -> Entry {
        Entry {
            builds: 0,
            first: seed.count(),
            seed,
        }
    }
}

/// Where the last build of a program left its counted types, and what they were.
pub(super) struct LastCounted {
    key: Key,
    /// Not read for a version, which starts from the version before, until it leaves its own.
    last: Option<Entry>,
    /// What to start from where `last` isn't fit to.
    starter: Option<CountedSeed>,
    /// It is of a version of a running program, which starts from the version before.
    version: bool,
    /// The program wherever it lies; `None` for a file in no package.
    named: Option<Named>,
}

/// A program by its name ([`BuildOptions::program_name`]): under this key lies the key of the entry its
/// last build left, in whichever checkout.
struct Named(Key);

impl Named {
    fn of(opts: &BuildOptions, target: &str, dev: bool) -> Option<Named> {
        let what = format!("{}\0{dev}", opts.program_name()?);
        Some(Named(key(target, what.as_bytes())))
    }

    /// What the program's last build elsewhere counted, for `program`.
    fn start(
        &self,
        cache: &velt_build_cache::Cache,
        program: &hir::Program,
    ) -> Option<CountedSeed> {
        let at = cache.get_key(LATEST, &self.0)?;
        let last = entry(cache, &Key(at.try_into().ok()?))?;
        let seed = Some(last).filter(Entry::is_fit)?.seed.of_another();
        seed.names_no_more(program).then_some(seed)
    }

    /// The entry under `key` is the last one now.
    fn note(&self, cache: &velt_build_cache::Cache, key: &Key) {
        if cache.get_key(LATEST, &self.0).is_none_or(|at| at != key.0) {
            cache.replace_key(LATEST, &self.0, &key.0);
        }
    }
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

/// Which of a package's two starters: a program takes the first that names no part of std it doesn't use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// Of all the package's functions.
    All,
    /// Of the plainest variant of each.
    Plain,
}

/// In the order they are tried.
const STARTS: [Start; 2] = [Start::All, Start::Plain];

fn starter_key(target: &str, package: &str, start: Start) -> Key {
    key(target, format!("{package}\0{start:?}").as_bytes())
}

/// Are both of `package`'s starters in the cache?
pub(crate) fn has_starter(package: &str) -> bool {
    let target = BuildOptions::default().target();
    build_cache::cache().is_some_and(|cache| {
        let there = |s: &Start| starter_of(cache, &target, package, *s).is_some();
        STARTS.iter().all(there)
    })
}

/// What the last build of the program in `input` left.
fn entry(cache: &velt_build_cache::Cache, key: &Key) -> Option<Entry> {
    let text = String::from_utf8(cache.get_key(KIND, key)?).ok()?;
    Entry::from_text(&text)
}

/// The starter of `package`, whichever version of it a program uses: what it names that another version
/// lacks is left out, and what that one has more is found.
fn starter_of(
    cache: &velt_build_cache::Cache,
    target: &str,
    package: &str,
    start: Start,
) -> Option<CountedSeed> {
    let text = cache.get_key(STARTER, &starter_key(target, package, start))?;
    CountedSeed::starter_from_text(std::str::from_utf8(&text).ok()?)
}

/// The starter of the first package `program` uses that has one.
/// Use the loader's names. A definition named `f::...` can be a closure in `f`,
/// and a local module can have the same path as an installed package.
fn starter_for(
    cache: &velt_build_cache::Cache,
    target: &str,
    files: &std::collections::BTreeMap<velt_common::FileId, String>,
    program: &hir::Program,
) -> Option<CountedSeed> {
    if files.is_empty() {
        return None;
    }
    // A package used for a type alias alone must not get ahead of one with code.
    let used = program.defs.iter().filter_map(|def| {
        let span = match def {
            hir::Def::Adt(a) => a.span,
            hir::Def::Fn(f) => f.span,
            _ => return None,
        };
        files.get(&span.file)
    });
    let mut packages = std::collections::BTreeSet::new();
    packages.extend(used);
    packages.into_iter().find_map(|p| {
        let mut starters = STARTS
            .iter()
            .filter_map(|s| starter_of(cache, target, p, *s))
            .map(|s| s.for_program(program));
        starters.find(|s| s.is_start_of(p, program))
    })
}

/// Leaves what the debug builds of `programs` for this machine counted for the first build of any other
/// program that uses `package`. Nothing where none of them left anything.
pub(crate) fn leave_starter(package: &str, start: Start, programs: &[impl AsRef<Path>]) {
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
        let key = starter_key(&target, package, start);
        cache.replace_key(STARTER, &key, starter.to_text().as_bytes());
    }
}

impl LastCounted {
    /// For a debug build of an executable and a whole lowering of `velt dev`
    /// ([`Session::dev_start`]), with a build cache; `None` for any other. A build that gives its
    /// key (`vir_key`) lowers as if it were the first.
    pub(super) fn of(
        sess: &Session,
        opts: &BuildOptions,
        dest: VirFor,
        program: &hir::Program,
    ) -> Option<LastCounted> {
        let linked = dest == VirFor::Link && opts.emit == Emit::Exe && !sess.generator_build;
        let dev = dest == VirFor::Jit && sess.dev_start != DevStart::Not;
        let build = linked && sess.counted_seed.is_none() && !vir_key::wanted();
        if opts.release || !(build || dev) {
            return None;
        }
        let cache = build_cache::cache()?;
        let input = std::path::absolute(&opts.input).ok()?;
        let target = opts.target();
        let input = input.as_os_str().as_encoded_bytes();
        let built = key(&target, input);
        let key = match dev {
            true => key(&target, &[input, b"\0dev"].concat()),
            false => built,
        };
        let version = sess.dev_start == DevStart::Next;
        let named = Named::of(opts, &target, dev);
        let (last, starter) = match std::env::var(COUNTED_START).as_deref() {
            Ok("off") => (Some(Entry::default()), None),
            Ok(package) => {
                let starters =
                    (STARTS.iter()).filter_map(|s| starter_of(cache, &target, package, *s));
                let mut starters = starters.map(|s| s.for_program(program));
                let starter = starters.find(|s| s.names_no_more(program));
                (Some(Entry::default()), starter)
            }
            Err(_) if version => (None, None),
            Err(_) => {
                let own = entry(cache, &key);
                // Not where it has one that isn't fit: that asks for a build from nothing, and two checkouts
                // would hand each other what they count too much.
                let is_new = own.is_none();
                // Nor from what the program counted when it used more of std: the check left that code out.
                let fits = |s: &CountedSeed| s.names_no_more(program);
                let last = own.filter(|e| fits(&e.seed)).unwrap_or_default();
                let first = !last.is_fit();
                let build = (dev && first).then(|| entry(cache, &built)).flatten();
                let build = build.filter(Entry::is_fit).map(|e| e.seed).filter(fits);
                let package = || starter_for(cache, &target, &sess.starter_files, program);
                let elsewhere = || named.as_ref().filter(|_| is_new)?.start(cache, program);
                let starter = build
                    .or_else(elsewhere)
                    .or_else(|| first.then(package).flatten());
                (Some(last), starter)
            }
        };
        Some(LastCounted {
            key,
            last,
            starter,
            version,
            named,
        })
    }

    /// The types to start from; `None` for a build from nothing.
    pub(super) fn seed(&self) -> Option<&CountedSeed> {
        match &self.last {
            _ if self.version => None,
            Some(last) if last.is_fit() => Some(&last.seed),
            _ => self.starter.as_ref(),
        }
    }

    /// Keeps what this build left for the next one.
    pub(super) fn keep(&self, seed: CountedSeed) {
        if let Some(cache) = build_cache::cache() {
            // One that started from another's entry, or from nothing, is the first of its own.
            let read = || entry(cache, &self.key).unwrap_or_default();
            let last = self
                .last
                .as_ref()
                .map_or_else(|| Cow::Owned(read()), Cow::Borrowed);
            let first = !self.version && !last.is_fit();
            let next = match first {
                true => Entry::first(seed),
                false => last.next(seed),
            };
            let text = next.to_text();
            cache.replace_key(KIND, &self.key, text.as_bytes());
            if let Some(named) = &self.named {
                named.note(cache, &self.key);
            }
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
