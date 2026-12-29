//! What of a kept lowering's tables the program it is of has already (kept.rs): most of a save's
//! entries are the last version's, and a large program has tens of thousands.

use crate::vir::{
    AggId, AggLayout, Changes, DebugTy, ExternFn, ExternId, Program, StaticData, StaticId,
};

/// How much of the tables the last version was given, and what was written there since.
#[derive(Default)]
pub(in crate::lower) struct Given {
    aggs: usize,
    statics: usize,
    externs: usize,
    debug_types: usize,
    aggs_written: Vec<u32>,
    statics_written: Vec<u32>,
    externs_written: Vec<u32>,
}

/// The tables of a lowering, whole.
#[derive(Clone, Copy)]
pub(in crate::lower) struct Whole<'a> {
    pub aggs: &'a [AggLayout],
    pub statics: &'a [StaticData],
    pub externs: &'a [ExternFn],
    /// Only grows: a type is described as it is put there.
    pub debug_types: &'a [DebugTy],
}

/// What the last version of each table hasn't.
pub struct Tables {
    aggs: Entries<AggLayout>,
    statics: Entries<StaticData>,
    externs: Entries<ExternFn>,
    debug_types: Entries<DebugTy>,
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
    pub fn now(&mut self, all: Whole<'_>) {
        *self = Given {
            aggs: all.aggs.len(),
            statics: all.statics.len(),
            externs: all.externs.len(),
            debug_types: all.debug_types.len(),
            ..Given::default()
        };
    }

    pub fn agg_written(&mut self, a: AggId) {
        if (a.0 as usize) < self.aggs {
            self.aggs_written.push(a.0);
        }
    }

    /// What the last version hasn't, which is given now.
    pub fn take(&mut self, all: Whole<'_>) -> Tables {
        let had = std::mem::take(self);
        self.now(all);
        Tables {
            aggs: Entries::of(all.aggs, had.aggs, had.aggs_written),
            statics: Entries::of(all.statics, had.statics, had.statics_written),
            externs: Entries::of(all.externs, had.externs, had.externs_written),
            debug_types: Entries::of(all.debug_types, had.debug_types, vec![]),
        }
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
pub(super) fn apply(program: &mut Program, tables: Tables) -> Changes {
    let Tables {
        aggs,
        statics,
        externs,
        debug_types,
    } = tables;
    let had = program.externs.len();
    externs.apply(&mut program.externs);
    debug_types.apply(&mut program.debug_types);
    Changes {
        funcs: vec![],
        renamed: false,
        names: program.externs.len() != had,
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

    /// [`Self::static_mut`] of an extern.
    pub(in crate::lower) fn extern_mut(&mut self, id: ExternId) -> &mut ExternFn {
        if (id.0 as usize) < self.given.externs {
            self.given.externs_written.push(id.0);
        }
        &mut self.externs[id.0 as usize]
    }

    /// The tables a version of the program has.
    pub(in crate::lower) fn whole_tables(&self) -> Whole<'_> {
        Whole {
            aggs: &self.aggs,
            statics: &self.statics,
            externs: &self.externs,
            debug_types: self.debug.as_ref().map_or(&[], |d| &d.types),
        }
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

    fn whole(statics: &[StaticData]) -> Whole<'_> {
        Whole {
            aggs: &[],
            statics,
            externs: &[],
            debug_types: &[],
        }
    }

    /// A save gives the entries it wrote and the new ones alone, and says which of the first are
    /// others: one written as it was is not.
    #[test]
    fn a_save_gives_what_it_wrote_of_a_table() {
        let mut lowering = vec![text("a"), text("b"), text("c")];
        let mut given = Given::default();
        given.now(whole(&lowering));
        let mut program = Program {
            statics: lowering.clone(),
            ..Program::default()
        };
        given.statics_written = vec![2, 0, 2];
        lowering[2] = text("d");
        lowering.push(text("e"));
        // Not the lowering's: gone with the next version.
        program.statics.push(text("x"));
        let changes = apply(&mut program, given.take(whole(&lowering)));
        assert!(program.statics == lowering);
        assert_eq!((changes.statics, changes.statics_from), (vec![2], 3));
        assert!(changes.aggs.is_empty());
        let none = apply(&mut program, given.take(whole(&lowering)));
        assert!(program.statics == lowering);
        assert_eq!((none.statics, none.statics_from), (vec![], 4));
    }
}
