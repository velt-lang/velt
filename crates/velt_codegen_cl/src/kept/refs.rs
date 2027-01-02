//! What a function refers to, by its place among all its lowered code names ([`Refs`]). Two
//! programs' functions with the same lowered code name as many things, each where the other does,
//! so compiled code that says "the third" is right in both without any name.

use rustc_hash::FxHashMap;
use velt_vir::vir::codec::Seen;
use velt_vir::vir::{Const, FuncId, SrcLoc};

/// The functions, externs and statics a function's code can name.
#[derive(Clone, Debug, Default)]
pub struct Refs {
    /// Each once: the function itself, what its lowered code names in that order, and what the
    /// passes may have it name.
    list: Vec<Const>,
    /// The number in `list` of everything its lowered code names, in order.
    pattern: Vec<u32>,
    /// The first place its lowered code is at: others in that file are counted from it.
    start: Option<SrcLoc>,
}

/// One of the program's things as a map's key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Named {
    Func(u32),
    Extern(u32),
    Static(u32),
}

impl Named {
    pub(super) fn of(c: &Const) -> Option<Named> {
        match c {
            Const::Func(f) => Some(Named::Func(f.0)),
            Const::Extern(e) => Some(Named::Extern(e.0)),
            Const::Static(s) => Some(Named::Static(s.0)),
            _ => None,
        }
    }
}

impl Refs {
    /// Those of function `id`, of whose code as the passes get it `seen` was read. `makes`: the functions
    /// they may turn its calls into calls of, in an order that is the same in every program.
    pub fn of(id: FuncId, seen: &Seen, makes: &[FuncId]) -> Refs {
        let mut refs = Refs {
            start: seen.runs.iter().find_map(|(_, at)| *at),
            ..Refs::default()
        };
        let mut known = FxHashMap::default();
        let mut number = |c: Const| {
            let key = Named::of(&c)?;
            Some(*known.entry(key).or_insert_with(|| {
                refs.list.push(c);
                refs.list.len() as u32 - 1
            }))
        };
        number(Const::Func(id));
        refs.pattern = seen.named.iter().cloned().filter_map(&mut number).collect();
        makes.iter().for_each(|&f| _ = number(Const::Func(f)));
        refs
    }

    /// Which of the things its code names are the same one, in order. It is part of what the
    /// function is: a text of its code spells two statics with the same contents alike, and code
    /// that names one twice is no code for a function that names two (their addresses differ).
    pub fn pattern(&self) -> &[u32] {
        &self.pattern
    }

    /// The place the function's lines are counted from, so that they hold wherever it is in its file.
    pub fn start(&self) -> Option<SrcLoc> {
        self.start
    }

    /// Everything, by number.
    pub fn list(&self) -> &[Const] {
        &self.list
    }

    /// The number of each.
    pub(super) fn numbers(&self) -> FxHashMap<Named, u32> {
        let named = self.list.iter().filter_map(Named::of);
        named.zip(0..).collect()
    }
}
