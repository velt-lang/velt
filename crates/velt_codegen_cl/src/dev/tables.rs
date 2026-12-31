//! A type's table over the versions: its address tells the type of a value, so there is one of each, and what
//! the program asks of an `any` for the first time is written into it (`velt_vir::asked_slots`).

use std::sync::atomic::{AtomicU64, Ordering};

use rustc_hash::FxHashMap;
use velt_vir::asked_slots::{asked, table, Filled, Table, CYCLES, WHOLE_TABLE};
use velt_vir::fingerprint::Fingerprint;
use velt_vir::vir::{Program, StaticData};

use super::DevSession;

/// The bytes of `program`'s tables, by static, each with room for every slot.
pub(crate) fn whole(program: &Program) -> FxHashMap<usize, Vec<u8>> {
    let tables = (program.statics.iter().enumerate()).filter_map(|(i, s)| {
        let of = table(program, s)?;
        let mut bytes = s.bytes.to_vec();
        // (A class's has its slot always.)
        if of == Table::Any {
            bytes.resize(WHOLE_TABLE, 0);
        }
        Some((i, bytes))
    });
    tables.collect()
}

/// What is in the slots asked for, by the contents of the table, which leave them out.
pub(super) type Asked = FxHashMap<Fingerprint, FxHashMap<u32, String>>;

/// Notes the slots asked for in the static `data`, whose contents are `print`, in `all`, if it is a table.
pub(super) fn note_asked(
    all: &mut Asked,
    program: &Program,
    data: &StaticData,
    print: impl FnOnce() -> Fingerprint,
) {
    let Some(of) = table(program, data) else {
        return;
    };
    let slots = all.entry(print()).or_default();
    slots.extend(asked(program, of, data).into_iter().map(|(at, filled)| {
        let what = match filled {
            Filled::By(key) => key.to_string(),
            Filled::Word(n) => n.to_string(),
        };
        (at, what)
    }));
}

/// What a slot of a running table gets.
#[derive(Clone)]
enum Content {
    By(String),
    Word(u64),
}

/// A slot of a running table to fill, by its address.
#[derive(Clone)]
pub(super) struct Empty(usize, Content);

impl DevSession {
    /// The slots that `tables` of `program`, by contents, fill and the running program's copies don't.
    /// `None`: a copy has something else in one, as an earlier version did.
    pub(super) fn empty_slots(
        &self,
        program: &Program,
        tables: impl Iterator<Item = (Fingerprint, usize)>,
    ) -> Option<Vec<Empty>> {
        let (mut out, mut without, mut any) = (vec![], false, false);
        for (print, i) in tables {
            let data = &program.statics[i];
            let Some(of) = table(program, data) else {
                continue;
            };
            let slots = asked(program, of, data);
            let cycles = slots.iter().any(|(at, _)| *at == CYCLES);
            any |= cycles;
            let Some(&address) = self.tables.get(&print) else {
                continue;
            };
            // Nothing for the collection of cycles is an answer in a program that has one.
            without |= of == Table::Any
                && !cycles
                && word(address + CYCLES as usize).load(Ordering::Relaxed) != 0;
            for (at, filled) in slots {
                let slot = address + at as usize;
                let has = word(slot).load(Ordering::Relaxed);
                let (same, to) = match filled {
                    Filled::By(key) => {
                        let to = self.slots.get(key).map(|s| s.1 as u64);
                        (to == Some(has), Content::By(key.to_string()))
                    }
                    Filled::Word(n) => (n == has, Content::Word(n)),
                };
                match has {
                    0 => out.push(Empty(slot, to)),
                    _ if same => {}
                    _ => return None,
                }
            }
        }
        (!(any && without)).then_some(out)
    }

    /// Fills `empty`, once the functions have their slots and before any code of the new version runs.
    pub(super) fn fill(&self, empty: &[Empty]) -> Result<(), String> {
        let found = empty.iter().map(|Empty(slot, to)| match to {
            Content::Word(n) => Ok((*slot, *n)),
            Content::By(key) => (self.slots.get(key))
                .map(|s| (*slot, s.1 as u64))
                .ok_or_else(|| format!("ICE: `{key}` of a type's table was not made")),
        });
        for (slot, to) in found.collect::<Result<Vec<_>, _>>()? {
            word(slot).store(to, Ordering::Release);
        }
        Ok(())
    }
}

/// The word at `slot`, one of a table that a version of this session defined.
fn word(slot: usize) -> &'static AtomicU64 {
    // SAFETY: every version defines a type's table writable, aligned to 8 bytes and with room for each slot
    // (`whole`), and its data is never freed. Code of the program only loads the word, and no code that runs
    // reads it before it is filled (`velt_vir::asked_slots`).
    unsafe { &*(slot as *const AtomicU64) }
}
