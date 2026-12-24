//! Numbers for types, files and definitions in symbols and keys: in the order lowering meets them.

use velt_sema::hir::{DefId, TyId};

use super::record::{self, Said, Say};
use super::Cx;

/// What [`Cx::number_of`] numbers.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Numbered {
    /// A type a view, an error tag or a generic function's table names.
    Type,
    /// A source file.
    File,
    /// A definition.
    Def,
}

impl Cx<'_> {
    /// A number for the type, file or definition `id`, for a symbol or a key in the program, in
    /// the order lowering meets them: never the id itself, which depends on what sema loaded and
    /// when, and the VIR must not (docs/internals/design/lazy-std.md "Loading on demand").
    pub(super) fn number_of(&mut self, kind: Numbered, id: u32) -> u32 {
        let next = self.numbered.len() as u32 + 1;
        let n = *self.numbered.entry((kind, id)).or_insert(next);
        let of = || match kind {
            Numbered::Type => TyId(id).say(),
            Numbered::File => Said::File(id),
            Numbered::Def => DefId(id).say(),
        };
        record::asked("number", of, || n.say());
        n
    }
}
