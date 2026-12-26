//! Field-only interfaces of one shape that hold themselves (#6146): `interface A { v: number; next:
//! A | null }` and a `B` of the same fields are one type for TypeScript. A field-only interface is the
//! anonymous object type of its fields for lowering (`Ctx::readonly_twins`), and two that spell the
//! same fields have one. Those of `A` and `B` differ in the interface they name, so they are compared
//! here as TypeScript compares them, taking two interfaces for alike while their own fields are
//! compared, and the later one gets the object type of the first. Each pair is compared once: one
//! found different stays that, and one found alike does when none is being compared that it was
//! found alike by.
//!
//! The fields have the same names in the same order, as where the interfaces hold nothing of
//! themselves; `readonly` doesn't count. A union on the way (`string | A` and `string | B`) is one for
//! lowering when its members are (`crate::union_layouts`), but for one that holds itself in an array or
//! a function without an interface between. Generic interfaces are left as they are: two instances are
//! one where their interfaces have one object type already and their type arguments are alike.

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
    let mut compared = Alike::default();
    for group in groups.into_values().filter(|g| g.len() > 1) {
        for (i, &d) in group.iter().enumerate().filter(|(_, d)| new.contains(d)) {
            let first = group[..i]
                .iter()
                .copied()
                .find(|&f| twin(cx, f) != twin(cx, d) && compared.objects(cx, f, d));
            found.extend(first.map(|f| (d, f)));
        }
    }
    found.sort_unstable();
    for (d, f) in found {
        let (Some(to), Some(own)) = (twin(cx, f), twin(cx, d)) else {
            continue;
        };
        // One with read-only arrays is the one with mutable ones before lowering
        // (`Ctx::array_twins`): that takes part here, or the two would stand for one another.
        let (to, own) = (mutable(cx, to), mutable(cx, own));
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

/// Object type `d` with its read-only arrays mutable.
fn mutable(cx: &Ctx, d: DefId) -> DefId {
    cx.array_twins.get(&d).copied().unwrap_or(d)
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

/// Do `a` and `b` have fields of the same names, and none type parameters?
fn same_names(cx: &Ctx, a: DefId, b: DefId) -> bool {
    let (Some(a), Some(b)) = (cx.adt(a), cx.adt(b)) else {
        return false;
    };
    a.generics.len() == 0
        && b.generics.len() == 0
        && a.fields.len() == b.fields.len()
        && (a.fields.iter().zip(&b.fields))
            .all(|(a, b)| a.name == b.name && a.optional == b.optional)
}

/// Object types compared, each pair once.
#[derive(Default)]
struct Alike {
    /// The pairs decided for good.
    decided: FxHashMap<(DefId, DefId), bool>,
    /// The pairs taken for alike, in the order met: those being compared, and those found alike
    /// that a pair still being compared was taken for alike in.
    assumed: Vec<(DefId, DefId)>,
    /// Where each is in `assumed`.
    at: FxHashMap<(DefId, DefId), usize>,
    /// The first of `assumed` that the pair being compared was found alike by so far.
    by: Option<usize>,
    unions: u32,
}

impl Alike {
    fn objects(&mut self, cx: &Ctx, a: DefId, b: DefId) -> bool {
        if a == b || twin(cx, a) == twin(cx, b) {
            return true;
        }
        let pair = (a.min(b), a.max(b));
        if let Some(&alike) = self.decided.get(&pair) {
            return alike;
        }
        if let Some(&i) = self.at.get(&pair) {
            self.by = Some(self.by.map_or(i, |by| by.min(i)));
            return true;
        }
        let start = self.assumed.len();
        self.assumed.push(pair);
        self.at.insert(pair, start);
        let (by, unions) = (self.by.take(), std::mem::take(&mut self.unions));
        let alike = same_names(cx, a, b) && {
            let tys = |d: DefId| -> Vec<TyId> {
                cx.adt(d)
                    .map_or(vec![], |a| a.fields.iter().map(|f| f.declared).collect())
            };
            self.all(cx, &tys(a), &tys(b))
        };
        self.unions = unions;
        // Found alike by a pair before this one: decided with that.
        let open = alike && self.by.is_some_and(|i| i < start);
        if !open {
            for p in self.assumed.drain(start..) {
                self.at.remove(&p);
                // Those found alike by one that isn't may be either.
                if alike || p == pair {
                    self.decided.insert(p, alike);
                }
            }
            self.by = by;
        } else {
            self.by = self.by.into_iter().chain(by).min();
        }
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
            // Instances of generic interfaces are one where the interfaces are and their type
            // arguments are (`Get<A>` and `Has<B>`).
            (TyKind::Adt(a, x), TyKind::Adt(b, y)) if !(x.is_empty() && y.is_empty()) => {
                let twin = |d: &DefId| cx.readonly_twins.get(d);
                cx.field_only_of.contains_key(a)
                    && cx.field_only_of.contains_key(b)
                    && twin(a).is_some_and(|t| twin(b) == Some(t))
                    && self.all(cx, x, y)
            }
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
