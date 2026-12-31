//! The slots of a type's `any` table that are filled for every type or for none: as the program asks for
//! what they do (`Number(x)`, `Object.keys(x)`, a write through an `any`, the collection of cycles that go
//! through one). And the one of a class's table by which such a collection goes through its instances.
//!
//! A first `Object.keys` of an `any` fills one in the table of each type the program holds as an `any`, and
//! the last one taken out empties it. `velt dev` keeps a type's table over such an edit, as code tells the
//! type of a value by its table's address: a hot-reload fingerprint leaves these slots out
//! (`fingerprint.rs`), and the swap writes those that the running program's table lacks. No code of a program
//! that doesn't ask reads one, so an empty slot is no answer to anything, and one left filled is read by nobody.
//!
//! A slot that a type has or lacks for what the type is (an accessor, `await` of a promise) is none of these.

use crate::lower::table_slots::{SLOT_WEAK_AT, WHOLE};
use crate::vir::{Const, Program, StaticData};

/// The glue in these slots, as its symbols spell it (lower/glue/names.rs). The slot for the collection of
/// cycles, beside them, has a function or a number.
const ASKED: [&str; 13] = [
    "anynumber",
    "anyget",
    "anyindex",
    "anycall",
    "anyapply",
    "anyset",
    "anysetindex",
    "anyhas",
    "anydelete",
    "anymember",
    "anykeys",
    "anyreflect",
    "anytryset",
];

/// What every `any` table points at.
const EACH: &str = "anytruthy";

/// What every class's table points at, and the glue in its slot.
const EACH_CLASS: &str = "objdrop";
const TRACES: &str = "objtrace";

/// The bytes of a table with every slot.
pub const WHOLE_TABLE: usize = WHOLE;

/// Where the slot for the collection of cycles is.
pub const CYCLES: u32 = SLOT_WEAK_AT;

/// What one of these slots holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filled<'p> {
    /// The function with this symbol.
    By(&'p str),
    Word(u64),
}

/// The kind of glue that `symbol` names.
fn kind(symbol: &str) -> Option<&str> {
    Some(symbol.strip_prefix("_G")?.split_once('_')?.0)
}

/// Is `symbol` a function in one of these slots, and in no other place?
pub fn fills_one(symbol: &str) -> bool {
    kind(symbol).is_some_and(|name| name == TRACES || ASKED.contains(&name))
}

fn function<'p>(program: &'p Program, target: &Const) -> Option<&'p str> {
    let Const::Func(f) = target else { return None };
    Some(&program.funcs.get(f.0 as usize)?.symbol)
}

/// Whose table a static is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    /// The `any` table of a type.
    Any,
    /// A class's own.
    Class,
}

/// Which table is static `data`, if it is one with such slots?
pub fn table(program: &Program, data: &StaticData) -> Option<Table> {
    if data.address_free || data.symbol.is_some() || data.mutable.is_some() {
        return None;
    }
    let mut names = (data.relocs.iter()).filter_map(|(_, t)| kind(function(program, t)?));
    names.find_map(|name| match name {
        EACH if data.bytes.len() <= WHOLE_TABLE => Some(Table::Any),
        EACH_CLASS => Some(Table::Class),
        _ => None,
    })
}

/// Is the pointer to `target` at `at` of a `table` in one of these slots?
pub(crate) fn is_asked(program: &Program, table: Table, at: u32, target: &Const) -> bool {
    let name = || kind(function(program, target)?);
    match table {
        Table::Any => at == SLOT_WEAK_AT || name().is_some_and(|n| ASKED.contains(&n)),
        Table::Class => name() == Some(TRACES),
    }
}

/// These slots of static `data`, a `table`, by their place, and what is in them.
pub fn asked<'p>(program: &'p Program, table: Table, data: &StaticData) -> Vec<(u32, Filled<'p>)> {
    let functions = data
        .relocs
        .iter()
        .filter(|(at, t)| is_asked(program, table, *at, t));
    let mut out: Vec<_> = functions
        .filter_map(|(at, t)| Some((*at, Filled::By(function(program, t)?))))
        .collect();
    let word = weak_word(data);
    if table == Table::Any && word != 0 {
        out.push((SLOT_WEAK_AT, Filled::Word(word)));
    }
    out
}

/// The number in the slot for the collection of cycles.
fn weak_word(data: &StaticData) -> u64 {
    let at = SLOT_WEAK_AT as usize;
    let word = data.bytes.get(at..at + 8).and_then(|w| w.try_into().ok());
    word.map_or(0, u64::from_le_bytes)
}

/// The bytes of static `data`, a `table`, without these slots, nor the room for them at the end of an `any`
/// table.
pub(crate) fn bytes_without(program: &Program, table: Table, data: &StaticData) -> Vec<u8> {
    let mut bytes = data.bytes.to_vec();
    if table == Table::Class {
        return bytes;
    }
    let at = SLOT_WEAK_AT as usize;
    if let Some(word) = bytes.get_mut(at..at + 8) {
        word.fill(0);
    }
    let relocs = (data.relocs.iter()).filter(|(at, t)| !is_asked(program, table, *at, t));
    let pointers = relocs.map(|(at, _)| *at as usize + 8).max().unwrap_or(0);
    let words = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    bytes.truncate(pointers.max(words.next_multiple_of(8)));
    bytes
}

#[cfg(test)]
mod tests {
    use super::{ASKED, EACH, EACH_CLASS, TRACES};
    use crate::lower::Glue;

    #[test]
    fn the_names_are_those_of_the_glue() {
        let glue = [
            Glue::AnyNumber,
            Glue::AnyGet,
            Glue::AnyIndex,
            Glue::AnyCall,
            Glue::AnyApply,
            Glue::AnySet,
            Glue::AnySetIndex,
            Glue::AnyHas,
            Glue::AnyDelete,
            Glue::AnyMember,
            Glue::AnyKeys,
            Glue::AnyReflect,
            Glue::AnyTrySet,
        ];
        assert_eq!(glue.map(Glue::name), ASKED);
        assert_eq!(Glue::AnyTruthy.name(), EACH);
        assert_eq!(Glue::ObjDrop.name(), EACH_CLASS);
        assert_eq!(Glue::ObjTrace.name(), TRACES);
    }
}
