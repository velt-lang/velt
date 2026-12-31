//! The types a seed names in another program: those its type table has, and those lowering made in the
//! seed's program, which are made here.

use std::collections::BTreeMap;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{Def, DefId, TyId, TyKind};

use super::super::set_kinds::Holds;
use super::super::Boxing;
use super::begins::Begins;
use super::names::Names;
use super::{CountedSeed, Made};
use crate::lower::{record, Cx};

/// Before the name of an object type or a union that is written as its members.
const SHAPE: &str = "shape ";

impl Cx<'_> {
    /// Counts in `next`, what the first pass ended with, the types that `seed` counts and that weren't there
    /// when the pass began: the version the seed is of had them of an earlier one, where this program makes
    /// them as it is lowered (the `(() => void)[]` of a field's type). They are counted from the next pass on.
    pub(in crate::lower) fn seed_made(&mut self, next: &mut Boxing, seed: &CountedSeed) {
        let Some(names) = seed.types.first().filter(|_| !seed.for_build) else {
            return;
        };
        if names.len() <= next.boxes.all(record::between()).count() {
            return;
        }
        let made = self.seed_types(seed, &FxHashMap::default(), &Names::default());
        let made = names.iter().filter_map(|n| made.get(n)).flatten().copied();
        let made: Vec<TyId> = made.filter(|&t| self.belongs(t, Holds::Boxed)).collect();
        next.boxes.extend(made);
    }

    /// The types of this program that `seed` names, by name: the one lowering uses of those
    /// spelled alike. A twin (`TyTable::twin`) is spelled as the type it stands for, and an
    /// object type as every other of its shape (`Cx::canon`): taking another one of them left
    /// the one lowering asks about uncounted, for a second pass to find.
    pub(super) fn seed_types(
        &mut self,
        seed: &CountedSeed,
        defs: &FxHashMap<String, Vec<DefId>>,
        names: &Names,
    ) -> FxHashMap<String, Vec<TyId>> {
        let proxies = (seed.proxies.iter()).flat_map(|p| p.types.iter().chain(&p.traced));
        let parts = seed.made.iter().flat_map(|(.., parts)| parts);
        let tables = seed.iface_tables.iter().map(|t| &t.ty);
        let lists = (seed.lists.iter())
            .flat_map(|(_, args, _, lists)| args.iter().chain(lists.iter().flatten()));
        let wanted: FxHashSet<&String> = (seed
            .types
            .iter()
            .flatten()
            .chain(proxies)
            .chain(seed.unseeded_types.iter().flatten())
            .chain(seed.traced.iter().flat_map(|t| t.types()))
            .chain(parts)
            .chain(tables)
            .chain(lists))
        .collect();
        let mentioned = self.mentioned(wanted.iter().copied());
        let begins = Begins::new(wanted.iter().copied());
        let mut begin = String::new();
        let named: Vec<(String, TyId)> = (0..self.types.len())
            .map(|i| TyId(i as u32))
            .filter(|&t| !self.types.left.has_type(t))
            .filter(|&t| self.may_be_named(&mentioned, t))
            .filter(|&t| {
                let can = self.begins_a_name(&begins, t, &mut begin);
                debug_assert!(can || !wanted.contains(&self.seed_type_name(t, names)));
                can
            })
            .filter(|&t| self.types.get(self.raw_kind(t)) == Some(t))
            .map(|t| (self.seed_type_name(t, names), t))
            .filter(|(name, _)| wanted.contains(&name))
            .collect();
        let mut found: FxHashMap<String, Vec<TyId>> = FxHashMap::default();
        for (name, t) in named {
            let t = self.canon(t);
            let all = found.entry(name).or_default();
            if !all.contains(&t) {
                all.push(t);
            }
        }
        let mut shapes: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
        let shaped =
            |(_, what, _): &(_, Made, _)| matches!(what, Made::Class(n) if n.starts_with(SHAPE));
        let defs_now = match seed.made.iter().any(shaped) {
            true => self.hir.all_defs(record::between()).len(),
            false => 0,
        };
        for i in 0..defs_now {
            let d = DefId(i as u32);
            if let Some(name) = self.shape_name(d) {
                shapes.entry(name).or_default().push(d);
            }
        }
        // In the order lowering made them: a list sorted by the types' numbers (the implementations a
        // trace asks for, the instances of a generic class) is then the one a build from nothing
        // has, and so is the order of its code. A part comes before what it is part of, unless
        // an edit changed that: until no more can be made.
        loop {
            let n = found.len();
            for (name, what, parts) in &seed.made {
                if found.contains_key(name) {
                    continue;
                }
                // None of a name that two types have: which one it was made of isn't known.
                let one = |p: &String| match found.get(p).map(Vec::as_slice) {
                    Some([t]) => Some(*t),
                    _ => None,
                };
                let parts: Option<Vec<TyId>> = parts.iter().map(one).collect();
                let Some(parts) = parts else { continue };
                for kind in self.made_kinds(what, parts, defs, &shapes) {
                    let t = self.intern(kind);
                    let t = self.canon(t);
                    // Several object types may be written alike.
                    if self.seed_type_name(t, names) == *name {
                        found.insert(name.clone(), vec![t]);
                        break;
                    }
                }
            }
            if found.len() == n {
                return found;
            }
        }
    }

    /// The name of `d`, a generic object type or union, which is how it is written: others may be
    /// written so too.
    fn shape_name(&self, d: DefId) -> Option<String> {
        self.generic_shape(d).map(|shape| format!("{SHAPE}{shape}"))
    }

    /// The types that may be `what` of `parts` in this program.
    fn made_kinds(
        &self,
        what: &Made,
        parts: Vec<TyId>,
        defs: &FxHashMap<String, Vec<DefId>>,
        shapes: &FxHashMap<String, Vec<DefId>>,
    ) -> Vec<TyKind> {
        let of_def = |name: &String| {
            let all = defs.get(name).or_else(|| shapes.get(name));
            // It may have other type parameters in this version.
            let takes = |d: &&DefId| {
                let n = match self.hir.def(**d) {
                    Def::Adt(a) => a.generics,
                    Def::Enum(e) => e.generics,
                    Def::Interface(i) => i.generics,
                    _ => return false,
                };
                n as usize == parts.len()
            };
            all.into_iter().flatten().filter(takes).copied().collect()
        };
        let one = match (what, parts.as_slice()) {
            (Made::Class(name), _) => {
                let all: Vec<DefId> = of_def(name);
                return (all.into_iter())
                    .map(|d| TyKind::Adt(d, parts.clone()))
                    .collect();
            }
            (Made::Iface(name), _) => {
                let all: Vec<DefId> = of_def(name);
                return (all.into_iter())
                    .map(|d| TyKind::Dyn(d, parts.clone()))
                    .collect();
            }
            (Made::Array, &[e]) => TyKind::Array(e),
            (Made::Option(n), &[e]) => TyKind::Option(e, *n),
            (Made::Shared, &[e]) => TyKind::Shared(e),
            (Made::Ptr, &[e]) => TyKind::Ptr(e),
            (Made::Map, &[k, v]) => TyKind::Map(k, v),
            (Made::Promise, &[v, e]) => TyKind::Promise(v, e),
            (Made::Result, &[v, e]) => TyKind::Result(v, e),
            (Made::Fn(rest), [params @ .., ret, throws]) => TyKind::FnPtr {
                params: params.to_vec(),
                ret: *ret,
                throws: *throws,
                rest: *rest,
            },
            (Made::Tuple, _) => TyKind::Tuple(parts),
            (Made::Plain(kind), []) => kind.clone(),
            _ => return vec![],
        };
        vec![one]
    }

    /// [`CountedSeed::made`] of `types`: those lowering made, and those among their parts, in the
    /// order it made them.
    pub(super) fn made_types(
        &self,
        types: impl Iterator<Item = TyId>,
        names: &Names,
    ) -> Vec<(String, Made, Vec<String>)> {
        let mut out: BTreeMap<u32, (String, Made, Vec<String>)> = BTreeMap::new();
        let mut work: Vec<TyId> = types.collect();
        while let Some(t) = work.pop() {
            if (t.0 as usize) < self.hir.types().len() {
                continue;
            }
            let (what, parts) = match self.raw_kind(t) {
                TyKind::Adt(d, args) => {
                    match self
                        .shape_name(*d)
                        .or_else(|| self.seed_def_name(*d, names))
                    {
                        Some(name) => (Made::Class(name), args.clone()),
                        None => continue,
                    }
                }
                TyKind::Dyn(d, args) => match self.seed_def_name(*d, names) {
                    Some(name) => (Made::Iface(name), args.clone()),
                    None => continue,
                },
                TyKind::Array(e) => (Made::Array, vec![*e]),
                TyKind::Option(e, n) => (Made::Option(*n), vec![*e]),
                TyKind::Tuple(es) => (Made::Tuple, es.clone()),
                TyKind::Map(k, v) => (Made::Map, vec![*k, *v]),
                TyKind::Promise(v, e) => (Made::Promise, vec![*v, *e]),
                TyKind::Result(v, e) => (Made::Result, vec![*v, *e]),
                TyKind::Shared(e) => (Made::Shared, vec![*e]),
                TyKind::Ptr(e) => (Made::Ptr, vec![*e]),
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest,
                } => {
                    let parts = params.iter().copied().chain([*ret, *throws]);
                    (Made::Fn(*rest), parts.collect())
                }
                k @ (TyKind::Unit | TyKind::Never | TyKind::Error | TyKind::Bool | TyKind::Str) => {
                    (Made::Plain(k.clone()), vec![])
                }
                _ => continue,
            };
            if let std::collections::btree_map::Entry::Vacant(e) = out.entry(t.0) {
                let of = parts.iter().map(|&p| self.seed_type_name(p, names));
                e.insert((self.seed_type_name(t, names), what, of.collect()));
                work.extend(parts);
            }
        }
        // Of several of one name the first, which stands for them.
        let mut seen = FxHashSet::default();
        (out.into_values())
            .filter(|(name, ..)| seen.insert(name.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Counted;
    use super::*;
    use crate::lower::whole::Whole;

    /// The names of a seed find the types that have them, whole: not another whose name begins
    /// alike, and nothing for a type the program no longer has.
    #[test]
    fn a_seed_finds_the_types_of_its_names_alone() {
        let hir = crate::tests::std_src::check_src(
            "class Point { x: number = 1 }\n\
             class Points { all: Point[] = [] }\n\
             type At = { p: Point; n: number };\n\
             type AtAll = { p: Points; n: number };\n\
             function f(a: Point[], b: Points[], c: Point | null, d: At, e: AtAll, g: Map<string, Point>,\n\
               h: Map<string, Points>, i: (p: Point) => void, j: (p: Points) => void): void {}\n\
             function main() {}\n",
        );
        let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
        let names = Names::default();
        let all: Vec<String> = (0..hir.types.len() as u32)
            .map(|i| cx.seed_type_name(TyId(i), &names))
            .filter(|n| n.contains("Point") && !n.contains("Points"))
            .collect();
        assert!(all.len() >= 6, "{all:?}");
        for name in &all {
            let gone = name.replace("Point", "Poin");
            let seed = CountedSeed(std::sync::Arc::new(Counted {
                types: vec![[name.clone(), gone].into()],
                ..Counted::default()
            }));
            let found = cx.seed_types(&seed, &FxHashMap::default(), &names);
            let found: Vec<&String> = found.keys().collect();
            assert_eq!(found, [name]);
        }
    }
}
