//! Numbers for types, files and definitions in symbols and keys: for types and definitions in the
//! order lowering meets them, for files from their paths.

use velt_sema::hir::{DefId, TyId};

use super::record::{self, Say};
use super::Cx;

/// What [`Cx::number_of`] numbers.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Numbered {
    /// A type a view, an error tag or a generic function's table names.
    Type,
    /// A definition.
    Def,
}

impl Cx<'_> {
    /// A number for the source file `file` in symbols, 0 for none: from its path, so that a
    /// function has one symbol in every program, whatever else it loads.
    pub(super) fn file_tag(&self, file: u32) -> u32 {
        let path = (self.locs.as_ref()).and_then(|l| l.shown_path(velt_common::FileId(file)));
        path.map_or(0, |p| crate::fingerprint::fingerprint(p) as u32)
    }

    /// A number for the type or definition `id`, for a symbol or a key in the program, in
    /// the order lowering meets them: never the id itself, which depends on what sema loaded and
    /// when, and the VIR must not (docs/internals/design/lazy-std.md "Loading on demand").
    pub(super) fn number_of(&mut self, kind: Numbered, id: u32) -> u32 {
        let next = self.numbered.len() as u32 + 1;
        let n = *self.numbered.entry((kind, id)).or_insert(next);
        let of = || match kind {
            Numbered::Type => TyId(id).say(),
            Numbered::Def => DefId(id).say(),
        };
        record::asked("number", of, || n.say());
        n
    }
}
