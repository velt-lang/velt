//! What a version of a program that is kept changed of the one before it (`velt dev`'s saves).

use super::{Function, Program};

/// See the module docs. Whoever keeps something of the version before looks at these alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// The functions made again and the new ones, by index in order.
    pub funcs: Vec<usize>,
    /// Whether one of the others has another symbol.
    pub renamed: bool,
    /// Whether there is a name that no function, or no extern, had.
    pub names: bool,
    /// The aggregates that are others, by index, of the `aggs_from` there were. Those after are new.
    pub aggs: Vec<usize>,
    pub aggs_from: usize,
    /// The same of the statics.
    pub statics: Vec<usize>,
    pub statics_from: usize,
}

impl Changes {
    /// What `now` has other than `was`, of whose functions `funcs` are other or new: found by looking at
    /// all of both.
    pub fn between(was: &Program, now: &Program, funcs: &[usize]) -> Changes {
        fn others<T: PartialEq>(was: &[T], now: &[T]) -> Vec<usize> {
            let both = was.iter().zip(now).enumerate();
            both.filter(|(_, (a, b))| a != b).map(|(i, _)| i).collect()
        }
        let symbols = (was.funcs.iter().zip(&now.funcs)).enumerate();
        let renamed = |(i, (a, b)): (usize, (&Function, &Function))| {
            a.symbol != b.symbol && !funcs.contains(&i)
        };
        Changes {
            funcs: funcs.to_vec(),
            renamed: symbols.into_iter().any(renamed),
            names: true,
            aggs: others(&was.aggs, &now.aggs),
            aggs_from: was.aggs.len(),
            statics: others(&was.statics, &now.statics),
            statics_from: was.statics.len(),
        }
    }

    /// What this and the version before it, which changed `before`, changed together.
    pub fn after(self, before: Changes) -> Changes {
        let both = |mut a: Vec<usize>, b: Vec<usize>| {
            a.extend(b);
            a.sort_unstable();
            a.dedup();
            a
        };
        let old = |mut of: Vec<usize>, from: usize| {
            of.retain(|&i| i < from);
            of
        };
        Changes {
            funcs: both(before.funcs, self.funcs),
            renamed: before.renamed || self.renamed,
            names: before.names || self.names,
            aggs: old(both(before.aggs, self.aggs), before.aggs_from),
            aggs_from: before.aggs_from,
            statics: old(both(before.statics, self.statics), before.statics_from),
            statics_from: before.statics_from,
        }
    }

    /// The statics that are others or new, of a program that has `len`.
    pub fn statics_now(&self, len: usize) -> impl Iterator<Item = usize> + '_ {
        (self.statics.iter().copied()).chain(self.statics_from..len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_versions_change_what_each_did() {
        let first = Changes {
            funcs: vec![2, 4],
            renamed: false,
            names: true,
            aggs: vec![],
            aggs_from: 3,
            statics: vec![1],
            statics_from: 5,
        };
        // The second writes a static again that the first added.
        let second = Changes {
            funcs: vec![3, 4],
            renamed: true,
            names: false,
            aggs: vec![0],
            aggs_from: 3,
            statics: vec![0, 6],
            statics_from: 7,
        };
        let both = second.after(first);
        assert_eq!(both.funcs, [2, 3, 4]);
        assert!(both.renamed && both.names);
        assert_eq!((both.aggs.clone(), both.aggs_from), (vec![0], 3));
        assert_eq!((both.statics.clone(), both.statics_from), (vec![0, 1], 5));
        let now: Vec<usize> = both.statics_now(8).collect();
        assert_eq!(now, [0, 1, 5, 6, 7]);
    }
}
