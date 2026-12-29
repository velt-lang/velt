//! Which types and definitions a seed's names can mean. A program's type table holds all of std's
//! types in a check by units, and a seed names a few dozen: spelling each type to compare it took
//! longer than the lowering of a small program. A type's name has the name of every definition in it,
//! and of every field of its object types, so only those of which some name of the seed mentions all
//! are spelled.

use rustc_hash::FxHashSet;
use velt_sema::hir::{AdtKind, Def, DefId, TyId, TyKind};

use crate::lower::{record, Cx};

/// So deep a type is looked into: what lies below is taken as mentioned.
const DEPTH: u32 = 4;

/// What stands between the names of definitions in a type's (type_spelling.rs).
pub(super) const BETWEEN: &[char] = &[
    ' ', '<', '>', ',', '(', ')', '[', ']', '{', '}', ';', '|', '?', '=', '#', '@',
];

/// What names of a seed mention.
pub(super) struct Mentioned<'s> {
    words: FxHashSet<&'s str>,
    /// The definitions called by one of `words`.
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
    /// What `names` mention.
    pub(super) fn mentioned<'s>(&self, names: impl Iterator<Item = &'s String>) -> Mentioned<'s> {
        let words: FxHashSet<&str> = names
            .flat_map(|n| n.split(BETWEEN))
            .map(|w| w.trim_end_matches(':'))
            .collect();
        let defs = self.hir.all_defs(record::between()).iter();
        let defs = defs.map(|d| type_name(d).is_some_and(|n| in_words(&words, n)));
        Mentioned {
            defs: defs.collect(),
            words,
        }
    }

    /// Can `t` have one of the names `m` is of?
    pub(super) fn may_be_named(&self, m: &Mentioned, t: TyId) -> bool {
        self.named_in(m, t, 0, false)
    }

    /// [`Self::may_be_named`] at `depth`; `inside`: in the members of a generic object type or union,
    /// whose type parameters are written as its type arguments, which are looked into themselves.
    fn named_in(&self, m: &Mentioned, t: TyId, depth: u32, inside: bool) -> bool {
        if depth == DEPTH || self.is_ph(t) {
            return true;
        }
        let all = |ts: &[TyId]| (ts.iter()).all(|&t| self.named_in(m, t, depth + 1, inside));
        let member =
            |t: TyId, args: &[TyId]| self.named_in(m, t, depth + 1, inside || !args.is_empty());
        match self.raw_kind(t) {
            TyKind::Adt(d, args) => match self.hir.def(*d) {
                // Written as its members.
                Def::Adt(a) if a.kind == AdtKind::Anon => {
                    let named = |f: &velt_sema::hir::FieldDef| field_in_words(&m.words, &f.name);
                    all(args) && (a.fields.iter()).all(|f| named(f) && member(f.ty, args))
                }
                Def::Enum(e) if e.is_union => {
                    let mut members = e.variants.iter().flat_map(|v| &v.payload);
                    all(args) && members.all(|&t| member(t, args))
                }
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
            // Of generic code: what is counted has its type arguments.
            TyKind::Param(_) | TyKind::Op(..) => inside,
            _ => true,
        }
    }
}

/// Is `name` one of `words`, or may it be? One with a character of [`BETWEEN`] in it (an object
/// literal's) isn't looked for.
fn in_words(words: &FxHashSet<&str>, name: &str) -> bool {
    words.contains(name) || name.bytes().any(between)
}

/// Is `b` one of [`BETWEEN`]? (They are ASCII.) A program's names are all looked through, which a
/// search for a list of characters does several times slower.
fn between(b: u8) -> bool {
    const IS: [bool; 256] = {
        let mut is = [false; 256];
        let mut i = 0;
        while i < BETWEEN.len() {
            assert!(BETWEEN[i].is_ascii());
            is[BETWEEN[i] as usize] = true;
            i += 1;
        }
        is
    };
    IS[usize::from(b)]
}

/// The same for the name of a field, which is written quoted unless it is a word.
fn field_in_words(words: &FxHashSet<&str>, name: &str) -> bool {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    words.contains(name) || !name.chars().all(plain)
}

impl Mentioned<'_> {
    pub(super) fn has(&self, d: DefId) -> bool {
        self.defs.get(d.0 as usize).copied().unwrap_or(true)
    }
}
