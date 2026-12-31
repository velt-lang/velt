//! One kind of program-wide fact of a summary: a hash of what it says of the program, and apart from it
//! what it says of single definitions, by their names. An edit may make types nobody had, and be the first
//! to reach a part of std: what a fact says of a definition only one version has says nothing of the code
//! both have.

use std::hash::Hash;

use rustc_hash::{FxHashMap, FxHashSet};

use super::hashing::finish;

/// Something said of the definitions with these names, hashed (none: that the program needs a part of std).
type Item = (Vec<u64>, u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Fact {
    pub what: &'static str,
    /// Of the program.
    whole: u64,
    /// Of definitions, sorted.
    items: Vec<Item>,
}

/// Stands for the program where a name stands.
const PROGRAM: u64 = 0;

/// How a fact differs between two versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Differs {
    No,
    /// In what it says of definitions that only one version has.
    News,
    /// In what it says of std's definitions, and of types that no code declares, too.
    Made,
    Yes,
}

/// The names of a version's definitions, hashed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Defined {
    /// Those it has the code of.
    pub all: FxHashSet<u64>,
    /// Those the program's own code declares.
    pub declared: FxHashSet<u64>,
}

/// The parts of a [`Fact`], in any order.
pub(super) struct Parts {
    what: &'static str,
    whole: Vec<u64>,
    items: Vec<Item>,
}

/// The name of a definition, as an [`Item`] has it.
pub(super) fn named(name: &str) -> u64 {
    finish(name)
}

impl Parts {
    pub fn new(what: &'static str) -> Parts {
        Parts {
            what,
            whole: vec![],
            items: vec![],
        }
    }

    /// Something it says of the definitions `names`.
    pub fn add(&mut self, names: &[&str], says: impl Hash) {
        let names = names.iter().map(|n| named(n)).collect();
        self.items.push((names, finish(says)));
    }

    /// That each of `names` has `which`.
    pub fn all(&mut self, which: &str, names: Vec<&str>) {
        names.into_iter().for_each(|n| self.add(&[n], which));
    }

    /// That the program needs a part of std.
    pub fn reached(&mut self, says: impl Hash) {
        self.items.push((vec![], finish(says)));
    }

    /// Something it says of the program that std's code, or code an edit may add to a body, makes so.
    pub fn made(&mut self, says: impl Hash) {
        self.items.push((vec![PROGRAM], finish(says)));
    }

    /// Something it says of the program. (These in one order.)
    pub fn whole(&mut self, says: impl Hash) {
        self.whole.push(finish(says));
    }

    pub fn done(mut self) -> Fact {
        self.items.sort_unstable();
        Fact {
            what: self.what,
            whole: finish(self.whole),
            items: self.items,
        }
    }
}

impl Fact {
    /// How it differs from `newer`'s, whose version's definitions are `has`, where this one's are `had`.
    pub fn differs(&self, newer: &Fact, (had, has): (&Defined, &Defined)) -> Differs {
        if self.whole != newer.whole {
            return Differs::Yes;
        }
        if self.items == newer.items {
            return Differs::No;
        }
        let mut times: FxHashMap<&Item, (u32, u32)> = FxHashMap::default();
        self.items
            .iter()
            .for_each(|i| times.entry(i).or_default().0 += 1);
        newer
            .items
            .iter()
            .for_each(|i| times.entry(i).or_default().1 += 1);
        let mut found = Differs::News;
        // (Said once more of the same, as of a C function another module declares too, it is no other.)
        for ((names, _), _) in times.iter().filter(|(_, n)| n.0.min(n.1) == 0) {
            if names[..] == [PROGRAM] {
                found = Differs::Made;
                continue;
            }
            if names.is_empty()
                || names
                    .iter()
                    .any(|n| !had.all.contains(n) || !has.all.contains(n))
            {
                continue;
            }
            if names
                .iter()
                .any(|n| had.declared.contains(n) || has.declared.contains(n))
            {
                return Differs::Yes;
            }
            found = Differs::Made;
        }
        found
    }
}
