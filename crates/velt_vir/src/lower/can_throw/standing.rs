//! The types a value of which may be a proxy or a view, by which a field's read or write runs a
//! trap. Lowering tests the values of these types alone (`Cx::proxiable`), and by one set for a
//! whole pass, so the same set says here what may throw. A pass that finds more of them is followed
//! by another, for which the answers are found again.

use std::collections::BTreeSet;
use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, Def, DefId, Program, TyId, TyKind};

use super::{CanThrow, Viewed};
use crate::lower::boxing::Boxing;
use crate::lower::record::{self, Overview};
use crate::lower::Cx;

/// What a proxy or a view may stand in for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::lower) struct Standing {
    /// The roots of the class hierarchies.
    pub roots: BTreeSet<DefId>,
    /// The object types, by the names of their fields, sorted: what is asked of here are the
    /// checker's types, which lowering has under others of the same fields.
    pub shapes: BTreeSet<Vec<String>>,
    /// The arrays that may be views.
    pub arrays: Viewed,
    /// The records that may be views.
    pub records: Viewed,
    /// Is a file, by number, one that `velt dev` takes edits of (srcloc.rs)? Not what a proxy stands in for,
    /// but as lasting.
    pub edited: Rc<[bool]>,
}

pub(super) fn shape(a: &hir::AdtDef) -> Vec<String> {
    let mut names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
    names.sort_unstable();
    names
}

/// The classes and object types of `p` that no proxy stands in for.
pub(super) fn never_proxies(p: &Program, s: &Standing) -> FxHashSet<DefId> {
    let base = |d: DefId| match p.def(d) {
        Def::Adt(a) => a.base.and_then(|b| match p.types.kind(b) {
            TyKind::Adt(b, _) => Some(*b),
            _ => None,
        }),
        _ => None,
    };
    (0..p.defs.len() as u32)
        .map(DefId)
        .filter(|&d| match p.def(d) {
            Def::Adt(a) if a.kind == AdtKind::Class => {
                let root = std::iter::successors(Some(d), |&d| base(d)).last();
                root.is_none_or(|r| !s.roots.contains(&r))
            }
            Def::Adt(a) if a.kind == AdtKind::Anon => !s.shapes.contains(&shape(a)),
            _ => false,
        })
        .collect()
}

/// Is `f`, the function `d`, the constructor of its class? Its `this` is no proxy
/// (`FnLower::is_new_this`).
pub(super) fn constructs(p: &Program, d: DefId, f: &hir::FnDef) -> bool {
    f.self_ty.is_some_and(|t| match p.types.kind(t) {
        TyKind::Adt(c, _) => matches!(p.def(*c), Def::Adt(a) if a.ctor == Some(d)),
        _ => false,
    })
}

impl CanThrow {
    /// Would `s` have given other answers than what this was found by? (Of a program in which no
    /// trap throws only the records say anything, and whether there are views of arrays.)
    fn found_by_another(&self, s: &Standing) -> bool {
        self.standing.records != s.records
            || self.standing.arrays.is_empty() != s.arrays.is_empty()
            || self.runs_traps && self.standing != *s
    }
}

impl Cx<'_> {
    /// The names of the fields of the object types `types`.
    pub(in crate::lower) fn field_names_of<'a>(
        &self,
        types: impl Iterator<Item = &'a TyId>,
    ) -> BTreeSet<Vec<String>> {
        types
            .filter_map(|&t| match self.raw_kind(t) {
                TyKind::Adt(d, _) => match self.hir.def(*d) {
                    Def::Adt(a) => Some(shape(a)),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// What may be a proxy in a pass that starts from the counted types `b`.
    fn standing_of(&self, b: &Boxing, o: Overview<'_>) -> Standing {
        let mut arrays = Viewed::default();
        for &t in b.array_views.all(o) {
            arrays.note(&|d| self.hir.def(d), &self.types, t);
        }
        if b.tuple_views.all(o).next().is_some() {
            arrays.note_tuple();
        }
        let mut records = Viewed::default();
        for v in (b.record_views.all(o)).filter_map(|&t| self.view_record_value(t)) {
            records.note_of(&|d| self.hir.def(d), &self.types, v);
        }
        Standing {
            roots: b.proxy_roots.all(o).copied().collect(),
            shapes: self.field_names_of(b.proxy_types.all(o)),
            arrays,
            records,
            edited: self.edited_files(),
        }
    }

    fn edited_files(&self) -> Rc<[bool]> {
        let locs = self.locs.as_ref();
        locs.map(|l| l.edited.clone()).unwrap_or_default()
    }

    /// Did this pass, whose counted types are the program's, `b`, find what throws by others that a
    /// proxy may stand in for? One that started from a seed goes by what the seed says of them
    /// ([`Self::take_can_throw`]), which may miss one: its text leaves out a name with a line break.
    pub(in crate::lower) fn stands_otherwise(&self, b: &Boxing) -> bool {
        let Some(c) = &self.can_throw else {
            return false;
        };
        c.found_by_another(&self.standing_of(b, record::between()))
    }

    /// Takes over the answers `c` of the pass before, unless it found more that a proxy may stand
    /// in for. `seeded`: that of a pass that starts from a seed, whose types aren't found yet.
    pub(in crate::lower) fn take_can_throw(
        &mut self,
        c: Option<Rc<CanThrow>>,
        seeded: Option<Standing>,
    ) {
        self.standing = seeded.unwrap_or_else(|| self.standing_of(&self.boxing, record::between()));
        self.standing.edited = self.edited_files();
        self.can_throw = c.filter(|c| !c.found_by_another(&self.standing));
    }
}
