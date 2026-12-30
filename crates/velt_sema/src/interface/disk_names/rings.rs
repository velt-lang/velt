//! What a type is made of, and the types nobody declared that have themselves in them: a style with a list of
//! styles in it. A name by structure would have no end there.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{self, Def, DefId, TyId, TyKind};

/// Is `name` a type's text, not the name of a declaration? One of those ends in an identifier after its module's
/// path, which may have any character a file's name has.
pub(super) fn is_text(name: &str) -> bool {
    let own = name.rsplit("::").next().unwrap_or(name);
    crate::iface_names::is_text(name) || own.contains(['|', '['])
}

/// The text that stands for the name of a type nobody declared.
pub(super) fn name(def: &Def) -> Option<&str> {
    let name = match def {
        Def::Adt(a) => &a.name,
        Def::Enum(e) => &e.name,
        Def::Interface(i) => &i.name,
        Def::Fn(_) | Def::ExternFn(_) | Def::Global(_) | Def::Absent => return None,
    };
    Some(name.as_str()).filter(|name| is_text(name))
}

/// `kind` without the numbers in it, its definition, and the types in it.
pub(super) fn parts(kind: &TyKind) -> (String, Option<DefId>, Vec<TyId>) {
    let of = |what: &str, of: &[TyId]| (what.to_string(), None, of.to_vec());
    match kind {
        TyKind::Adt(d, args) => ("adt".into(), Some(*d), args.clone()),
        TyKind::Dyn(d, args) => ("dyn".into(), Some(*d), args.clone()),
        TyKind::Closure(d) => ("closure".into(), Some(*d), vec![]),
        TyKind::Array(x) => of("array", &[*x]),
        TyKind::Shared(x) => of("shared", &[*x]),
        TyKind::Ptr(x) => of("ptr", &[*x]),
        TyKind::Map(a, b) => of("map", &[*a, *b]),
        TyKind::Result(a, b) => of("result", &[*a, *b]),
        TyKind::Promise(a, b) => of("promise", &[*a, *b]),
        TyKind::Tuple(xs) => of("tuple", xs),
        TyKind::Option(x, nothing) => of(&format!("option {nothing:?}"), &[*x]),
        TyKind::Op(op, args) => of(&format!("op {op:?}"), args),
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } => of(
            &format!("function {rest}"),
            &[params, &[*ret, *throws][..]].concat(),
        ),
        // No definition and no other type is in these.
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Symbol
        | TyKind::Param(_)
        | TyKind::Literal(_)
        | TyKind::Simd(_) => of(&format!("{kind:?}"), &[]),
    }
}

/// The types that the structure of an undeclared type has.
fn within(def: &Def) -> Vec<TyId> {
    let fields = |f: &[hir::FieldDef]| f.iter().map(|f| f.ty).collect::<Vec<_>>();
    match def {
        Def::Adt(a) => [fields(&a.fields), a.base.into_iter().collect()].concat(),
        Def::Enum(e) => e.variants.iter().flat_map(|v| v.payload.clone()).collect(),
        Def::Interface(i) => {
            let throws = i.methods.iter().filter_map(|m| m.throws).collect();
            [fields(&i.fields), throws].concat()
        }
        Def::Fn(_) | Def::ExternFn(_) | Def::Global(_) | Def::Absent => vec![],
    }
}

/// The undeclared types of `p` that have themselves in them, with a number for those that have each other.
pub(super) fn of(p: &hir::Program) -> FxHashMap<DefId, usize> {
    let undeclared = |d: DefId| {
        p.defs
            .get(d.0 as usize)
            .is_some_and(|def| name(def).is_some())
    };
    let all: Vec<DefId> = (0..p.defs.len() as u32)
        .map(DefId)
        .filter(|d| undeclared(*d))
        .collect();
    // The undeclared ones directly in each: behind other types, but not in one of their own.
    let next: FxHashMap<DefId, Vec<DefId>> = (all.iter())
        .map(|&d| {
            let (mut work, mut seen) = (within(p.def(d)), FxHashSet::default());
            let mut found = vec![];
            while let Some(t) = work.pop() {
                if seen.insert(t) {
                    let (_, d, of) = parts(p.types.kind(t));
                    found.extend(d.filter(|d| undeclared(*d)));
                    work.extend(of);
                }
            }
            (d, found)
        })
        .collect();
    // Two are in one ring when each is reached from the other. Few are in any: those that reach themselves.
    let reached = |from: DefId| {
        let (mut work, mut seen) = (next[&from].clone(), FxHashSet::default());
        while let Some(d) = work.pop() {
            if seen.insert(d) {
                work.extend(&next[&d]);
            }
        }
        seen
    };
    let own: Vec<(DefId, FxHashSet<DefId>)> = (all.iter())
        .map(|&d| (d, reached(d)))
        .filter(|(d, seen)| seen.contains(d))
        .collect();
    let mut rings = FxHashMap::default();
    for (d, seen) in &own {
        let other = own
            .iter()
            .find(|(o, from)| seen.contains(o) && from.contains(d));
        rings.insert(*d, other.map_or(d.0, |o| o.0 .0) as usize);
    }
    rings
}
