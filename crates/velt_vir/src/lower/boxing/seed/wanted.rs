//! Which types and definitions a seed's names can mean. A program's type table holds all of std's
//! types in a check by units, and a seed names a few dozen: spelling each type to compare it took
//! longer than the lowering of a small program. A type's name has the name of every definition in it,
//! so only those whose definitions some name of the seed mentions are spelled.

use rustc_hash::FxHashSet;
use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

use crate::lower::{record, Cx};

/// So deep a type is looked into: what lies below is taken as mentioned.
const DEPTH: u32 = 4;

/// What stands between the names of definitions in a type's (type_spelling.rs).
const BETWEEN: &[char] = &[
    ' ', '<', '>', ',', '(', ')', '[', ']', '{', '}', ';', '|', '?', '=', '#', '@',
];

/// The definitions that names of a seed mention.
pub(super) struct Mentioned {
    defs: Vec<bool>,
}

/// The name of definition `d` in types (`Cx::def_name`); `None` for one that is no type.
fn type_name(d: &Def) -> Option<&str> {
    match d {
        Def::Adt(a) => Some(&a.name),
        Def::Enum(e) => Some(&e.name),
        Def::Interface(i) => Some(&i.name),
        _ => None,
    }
}

impl Cx<'_> {
    /// The definitions `names` mention, or may: a name with a space in it (an object literal's) isn't
    /// looked for.
    pub(super) fn mentioned<'s>(&self, names: impl Iterator<Item = &'s String>) -> Mentioned {
        let words: FxHashSet<&str> = names
            .flat_map(|n| n.split(BETWEEN))
            .map(|w| w.trim_end_matches(':'))
            .collect();
        let defs = self.hir.all_defs(record::between()).iter();
        let defs =
            defs.map(|d| type_name(d).is_some_and(|n| words.contains(n) || n.contains(BETWEEN)));
        Mentioned {
            defs: defs.collect(),
        }
    }

    /// Can `t` have one of the names `m` is of?
    pub(super) fn may_be_named(&self, m: &Mentioned, t: TyId, depth: u32) -> bool {
        if depth == DEPTH || self.is_ph(t) {
            return true;
        }
        let all = |ts: &[TyId]| ts.iter().all(|&t| self.may_be_named(m, t, depth + 1));
        match self.raw_kind(t) {
            TyKind::Adt(d, args) => match self.hir.def(*d) {
                // Written as its members.
                Def::Adt(a) if a.kind == AdtKind::Anon => {
                    a.fields.iter().all(|f| all(std::slice::from_ref(&f.ty)))
                }
                Def::Enum(e) if e.is_union => e.variants.iter().all(|v| all(&v.payload)),
                _ => m.has(*d) && all(args),
            },
            TyKind::Dyn(d, args) => m.has(*d) && all(args),
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                all(&[*e])
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => all(&[*a, *b]),
            TyKind::Tuple(ts) => all(ts),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => all(params) && all(&[*ret, *throws]),
            _ => true,
        }
    }
}

impl Mentioned {
    pub(super) fn has(&self, d: DefId) -> bool {
        self.defs.get(d.0 as usize).copied().unwrap_or(true)
    }
}
