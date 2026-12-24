//! Field-only interfaces of one shape that hold themselves (#6146): `interface A { v: number; next:
//! A | null }` and a `B` of the same fields are one type for TypeScript. A field-only interface is the
//! anonymous object type of its fields for lowering (`Ctx::readonly_twins`), and two that spell the
//! same fields have one. Those of `A` and `B` differ in the interface they name, so they are compared
//! here as TypeScript compares them, taking two interfaces for alike while their own fields are
//! compared, and the later one gets the object type of the first.
//!
//! The fields have the same names in the same order, as where the interfaces hold nothing of
//! themselves; `readonly` doesn't count. A union on the way (`string | A` and `string | B`) is one for
//! lowering when its members are (`crate::union_layouts`), but for one that holds itself in an array or
//! a function without an interface between. Generic interfaces are left as they are.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Unions entered without an interface between them.
const MAX_UNIONS: u32 = 8;

/// The field-only interfaces' object types `new` that are of one shape with another one get its
/// twin.
pub(super) fn unify(cx: &mut Ctx, new: &[DefId]) {
    // By the names of the fields: most programs have no two with the same.
    let mut all: Vec<DefId> = cx.field_only_of.keys().copied().collect();
    all.sort_unstable();
    let mut groups: FxHashMap<Vec<(String, bool)>, Vec<DefId>> = FxHashMap::default();
    for d in all {
        if let Some(names) = field_names(cx, d) {
            groups.entry(names).or_default().push(d);
        }
    }
    let new: FxHashSet<DefId> = new.iter().copied().collect();
    let mut found = vec![];
    for group in groups.into_values().filter(|g| g.len() > 1) {
        for (i, &d) in group.iter().enumerate().filter(|(_, d)| new.contains(d)) {
            let first = group[..i]
                .iter()
                .copied()
                .find(|&f| twin(cx, f) != twin(cx, d) && Alike::default().objects(cx, f, d));
            found.extend(first.map(|f| (d, f)));
        }
    }
    found.sort_unstable();
    for (d, f) in found {
        let (Some(to), Some(own)) = (twin(cx, f), twin(cx, d)) else {
            continue;
        };
        if to == own {
            continue;
        }
        if let Some(t) = cx.readonly_twins.get_mut(&d) {
            t.0 = to;
        }
        // The object type itself, which literals and written types of the fields have.
        cx.readonly_twins.insert(own, (to, None));
    }
}

/// Are `a` and `b` one type for lowering, as they hold unions whose members are (`string | A` and
/// `string | B`, of interfaces of one shape)?
pub(crate) fn alike(cx: &Ctx, a: TyId, b: TyId) -> bool {
    Alike::default().types(cx, a, b)
}

/// The object type lowering has for the interface's `d`.
fn twin(cx: &Ctx, d: DefId) -> Option<DefId> {
    cx.readonly_twins.get(&d).map(|t| t.0)
}

/// The names of `d`'s fields, and which are optional; `None` for a generic one.
fn field_names(cx: &Ctx, d: DefId) -> Option<Vec<(String, bool)>> {
    let a = cx.adt(d).filter(|a| a.generics.len() == 0)?;
    Some(
        a.fields
            .iter()
            .map(|f| (f.name.clone(), f.optional))
            .collect(),
    )
}

/// Two object types compared.
#[derive(Default)]
struct Alike {
    /// The pairs being compared, taken for alike.
    assumed: FxHashSet<(DefId, DefId)>,
    unions: u32,
}

impl Alike {
    fn objects(&mut self, cx: &Ctx, a: DefId, b: DefId) -> bool {
        if a == b || twin(cx, a) == twin(cx, b) || self.assumed.contains(&(a, b)) {
            return true;
        }
        if field_names(cx, a).is_none() || field_names(cx, a) != field_names(cx, b) {
            return false;
        }
        self.assumed.insert((a, b));
        let tys = |d: DefId| -> Vec<TyId> {
            cx.adt(d)
                .map_or(vec![], |a| a.fields.iter().map(|f| f.declared).collect())
        };
        let unions = std::mem::take(&mut self.unions);
        let alike = self.all(cx, &tys(a), &tys(b));
        self.unions = unions;
        alike
    }

    fn all(&mut self, cx: &Ctx, a: &[TyId], b: &[TyId]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| self.types(cx, a, b))
    }

    fn types(&mut self, cx: &Ctx, a: TyId, b: TyId) -> bool {
        if a == b {
            return true;
        }
        match (cx.ty.kind(a), cx.ty.kind(b)) {
            (TyKind::Array(a), TyKind::Array(b)) => self.types(cx, *a, *b),
            (TyKind::Option(a, n), TyKind::Option(b, m)) => n == m && self.types(cx, *a, *b),
            (TyKind::Tuple(a), TyKind::Tuple(b)) => self.all(cx, a, b),
            (TyKind::Adt(a, x), TyKind::Adt(b, y)) if a == b => self.all(cx, x, y),
            (TyKind::Adt(a, _), TyKind::Adt(b, _)) => {
                let object = |d: &DefId| cx.field_only_of.contains_key(d);
                match (
                    object(a) && object(b),
                    cx.union_payloads(*a),
                    cx.union_payloads(*b),
                ) {
                    (true, ..) => self.objects(cx, *a, *b),
                    (_, a, b) if !a.is_empty() && self.unions < MAX_UNIONS => {
                        self.unions += 1;
                        let alike = self.all(cx, &a, &b);
                        self.unions -= 1;
                        alike
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}
