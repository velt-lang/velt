//! What of a kept lowering's tables the program it is of has already (kept.rs): most of a save's
//! entries are the last version's, and a large program has tens of thousands.

use crate::vir::{AggId, AggLayout, Changes, Program, StaticData, StaticId};

/// How much of the tables the last version was given, and what was written there since.
#[derive(Default)]
pub(in crate::lower) struct Given {
    aggs: usize,
    statics: usize,
    aggs_written: Vec<u32>,
    statics_written: Vec<u32>,
}

/// What a table has that the last version's hasn't: the entries written again, by index, and the new
/// ones, which come after the `from` it had.
pub struct Entries<T> {
    from: usize,
    written: Vec<(u32, T)>,
    new: Vec<T>,
}

impl Given {
    /// The program has all of these now.
    pub fn now(&mut self, aggs: &[AggLayout], statics: &[StaticData]) {
        *self = Given {
            aggs: aggs.len(),
            statics: statics.len(),
            ..Given::default()
        };
    }

    pub fn agg_written(&mut self, a: AggId) {
        if (a.0 as usize) < self.aggs {
            self.aggs_written.push(a.0);
        }
    }

    /// What the last version hasn't, which is given now.
    pub fn take(
        &mut self,
        aggs: &[AggLayout],
        statics: &[StaticData],
    ) -> (Entries<AggLayout>, Entries<StaticData>) {
        let of = (
            Entries::of(aggs, self.aggs, std::mem::take(&mut self.aggs_written)),
            Entries::of(
                statics,
                self.statics,
                std::mem::take(&mut self.statics_written),
            ),
        );
        self.now(aggs, statics);
        of
    }
}

impl<T: Clone + PartialEq> Entries<T> {
    fn of(table: &[T], from: usize, mut written: Vec<u32>) -> Entries<T> {
        written.sort_unstable();
        written.dedup();
        Entries {
            from,
            written: (written.into_iter())
                .map(|i| (i, table[i as usize].clone()))
                .collect(),
            new: table[from..].to_vec(),
        }
    }

    /// Puts them into `table`, the last version's. The entries of it that are others now.
    fn apply(self, table: &mut Vec<T>) -> Vec<usize> {
        // (Whatever was added since is no lowering's.)
        table.truncate(self.from);
        let mut others = vec![];
        for (i, entry) in self.written {
            let was = &mut table[i as usize];
            if *was != entry {
                *was = entry;
                others.push(i as usize);
            }
        }
        table.extend(self.new);
        others
    }
}

/// Puts what a save gives of the tables into `program`.
pub(super) fn apply(
    program: &mut Program,
    (aggs, statics): (Entries<AggLayout>, Entries<StaticData>),
) -> Changes {
    Changes {
        funcs: vec![],
        renamed: false,
        names: false,
        aggs_from: aggs.from,
        statics_from: statics.from,
        aggs: aggs.apply(&mut program.aggs),
        statics: statics.apply(&mut program.statics),
    }
}

impl super::super::Cx<'_> {
    /// Static `id`, to write: in the last version of a kept lowering it is another then.
    pub(in crate::lower) fn static_mut(&mut self, id: StaticId) -> &mut StaticData {
        if (id.0 as usize) < self.given.statics {
            self.given.statics_written.push(id.0);
        }
        &mut self.statics[id.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> StaticData {
        StaticData {
            bytes: t.into(),
            ..StaticData::default()
        }
    }

    /// A save gives the entries it wrote and the new ones alone, and says which of the first are
    /// others: one written as it was is not.
    #[test]
    fn a_save_gives_what_it_wrote_of_a_table() {
        let mut lowering = vec![text("a"), text("b"), text("c")];
        let mut given = Given::default();
        given.now(&[], &lowering);
        let mut program = Program {
            statics: lowering.clone(),
            ..Program::default()
        };
        given.statics_written = vec![2, 0, 2];
        lowering[2] = text("d");
        lowering.push(text("e"));
        // Not the lowering's: gone with the next version.
        program.statics.push(text("x"));
        let changes = apply(&mut program, given.take(&[], &lowering));
        assert!(program.statics == lowering);
        assert_eq!((changes.statics, changes.statics_from), (vec![2], 3));
        assert!(changes.aggs.is_empty());
        let none = apply(&mut program, given.take(&[], &lowering));
        assert!(program.statics == lowering);
        assert_eq!((none.statics, none.statics_from), (vec![], 4));
    }
}
