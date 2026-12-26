//! The object types that hold themselves.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use crate::lower::record::Overview;
use crate::lower::whole::Whole;

/// Object types (anonymous ones, which field-only interfaces are by now) that reach themselves
/// through fields stored inline: nested object types, nullable values, tuples and union
/// payloads, not arrays, classes or other pointers.
pub(super) fn recursive_objects(hir: Whole<'_>, o: Overview<'_>) -> FxHashSet<DefId> {
    let objects: Vec<DefId> = (0..hir.all_defs(o).len() as u32)
        .map(DefId)
        .filter(|d| matches!(hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Anon))
        .collect();
    objects
        .into_iter()
        .filter(|&d| {
            let mut seen = FxHashSet::default();
            fields_of(hir, d)
                .into_iter()
                .any(|t| reaches(hir, t, d, &mut seen))
        })
        .collect()
}

fn fields_of(hir: Whole<'_>, d: DefId) -> Vec<TyId> {
    match hir.def(d) {
        hir::Def::Adt(a) if a.kind != AdtKind::Class => a.fields.iter().map(|f| f.ty).collect(),
        hir::Def::Enum(e) => e.variants.iter().flat_map(|v| v.payload.clone()).collect(),
        _ => vec![],
    }
}

/// Does a value of type `t` hold a `target` inline?
fn reaches(hir: Whole<'_>, t: TyId, target: DefId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    match hir.types().kind(t) {
        TyKind::Adt(d, args) => {
            // A class's type arguments are behind its pointer (`Map<string, G>`): not walked,
            // so `seen` holds only types reached inline.
            *d == target
                || matches!(hir.def(*d), hir::Def::Adt(a) if a.kind != AdtKind::Class)
                    && args.iter().any(|a| reaches(hir, *a, target, seen))
                || fields_of(hir, *d)
                    .into_iter()
                    .any(|f| reaches(hir, f, target, seen))
        }
        TyKind::Option(x, _) => reaches(hir, *x, target, seen),
        TyKind::Tuple(ts) => ts.iter().any(|x| reaches(hir, *x, target, seen)),
        TyKind::Result(a, b) => reaches(hir, *a, target, seen) || reaches(hir, *b, target, seen),
        _ => false,
    }
}
