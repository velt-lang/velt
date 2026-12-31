//! Which statics of a program a new version may take from an earlier one.

use velt_vir::fingerprint::Fingerprint;
use velt_vir::vir;

use super::facts::Facts;

/// The statics of a program, or of a part of one, that a version may take from an earlier one, by
/// their index there.
pub(super) struct Statics {
    /// The program has module state, and its descriptor (`None` too in a part that doesn't name it).
    pub(super) state: bool,
    pub(super) desc: Option<usize>,
    /// The tables that code may tell apart by address, by contents (`Facts::tables`).
    pub(super) tables: Vec<(Fingerprint, usize)>,
    /// The slots to fill in the running program's tables, those of the whole program where this is a part.
    pub(super) empty: Vec<super::tables::Empty>,
}

impl Statics {
    /// Those of the version whose facts are `facts`, which `index` numbers from the whole
    /// program's indices.
    pub(super) fn of(facts: &Facts, index: impl Fn(usize) -> Option<usize>) -> Statics {
        let desc = facts.module_state.as_ref().map(|m| m.desc.0 as usize);
        let tables = (facts.tables.iter())
            .filter(|(_, &i)| Some(i) != desc)
            .filter_map(|(&print, &i)| Some((print, index(i)?)));
        Statics {
            tables: tables.collect(),
            empty: vec![],
            state: desc.is_some(),
            desc: desc.and_then(&index),
        }
    }
}

/// The functions the module state descriptor `desc` (a static of `program`) points at.
pub(super) fn descriptor_functions(program: &vir::Program, desc: usize) -> Vec<usize> {
    let relocs = program.statics.get(desc).map_or(&[][..], |s| &s.relocs[..]);
    (relocs.iter())
        .filter_map(|(_, target)| match target {
            vir::Const::Func(f) => Some(f.0 as usize),
            _ => None,
        })
        .collect()
}
