//! The object types that hold themselves.

use rustc_hash::{FxHashMap, FxHashSet};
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
    let mut ends = Ends::default();
    objects
        .into_iter()
        .filter(|&d| !ends.all_below(hir, d) && holds_itself(hir, d))
        .collect()
}

fn holds_itself(hir: Whole<'_>, d: DefId) -> bool {
    let mut seen = FxHashSet::default();
    let fields = fields_of(hir, d);
    fields.into_iter().any(|t| reaches(hir, t, d, &mut seen))
}

/// The definitions below which no type holds itself inline, so that they don't either: nearly all
/// of them, found in one walk. The others are looked at one by one.
#[derive(Default)]
struct Ends(FxHashMap<DefId, bool>);

impl Ends {
    fn all_below(&mut self, hir: Whole<'_>, d: DefId) -> bool {
        if let Some(&known) = self.0.get(&d) {
            return known;
        }
        // Met again below itself: not one that ends.
        self.0.insert(d, false);
        let ends = match hir.def(d) {
            hir::Def::Adt(a) if a.kind != AdtKind::Class => {
                (a.fields.iter()).all(|f| self.below(hir, f.ty))
            }
            hir::Def::Enum(e) => {
                let mut held = e.variants.iter().flat_map(|v| &v.payload);
                held.all(|&t| self.below(hir, t))
            }
            _ => true,
        };
        self.0.insert(d, ends);
        ends
    }

    /// The same of what a value of type `t` holds inline, as [`reaches`] goes through it.
    fn below(&mut self, hir: Whole<'_>, t: TyId) -> bool {
        match hir.types().kind(t) {
            TyKind::Adt(d, args) => {
                let inline = matches!(hir.def(*d), hir::Def::Adt(a) if a.kind != AdtKind::Class);
                (!inline || args.iter().all(|&a| self.below(hir, a))) && self.all_below(hir, *d)
            }
            TyKind::Option(x, _) => self.below(hir, *x),
            TyKind::Tuple(ts) => ts.iter().all(|&x| self.below(hir, x)),
            TyKind::Result(a, b) => self.below(hir, *a) && self.below(hir, *b),
            _ => true,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lower::record;

    #[test]
    fn the_walk_over_all_leaves_out_none_that_holds_itself() {
        let hir = crate::tests::std_src::check_src(
            "type Next = { v: number; next: Next | null };\n\
             type Turn = { w: [number, Back] | null };\n\
             type Back = { t: Turn | null; s: string };\n\
             type Through = { u: string | Held };\n\
             type Held = { h: Through | null };\n\
             type Behind = { list: Behind[]; m: Map<string, Behind> };\n\
             type Pair<T> = { a: T; b: T };\n\
             type Paired = { p: Pair<Paired | null> };\n\
             type Above = { n: Next; b: Behind };\n\
             function f(a: Next, b: Turn, c: Through, d: Behind, e: Paired, g: Above): void {}\n\
             function main() {}\n",
        );
        let whole = Whole::new(&hir);
        let found = recursive_objects(whole, record::between());
        let each: FxHashSet<DefId> = (0..hir.defs.len() as u32)
            .map(DefId)
            .filter(|&d| matches!(hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Anon))
            .filter(|&d| holds_itself(whole, d))
            .collect();
        assert_eq!(found, each);
        // `Next`, `Turn`, `Back`, `Through`, `Held` and `Paired`; not `Behind` and `Above`.
        assert!(found.len() >= 6, "{found:?}");
        let mut ends = Ends::default();
        let above = hir.defs.iter().position(
            |d| matches!(d, hir::Def::Adt(a) if a.fields.iter().any(|f| f.name == "list")),
        );
        assert!(ends.all_below(whole, DefId(above.unwrap() as u32)));
    }
}
