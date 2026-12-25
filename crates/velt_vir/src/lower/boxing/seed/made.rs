//! The types a seed names in another program: those its type table has, and those lowering made in the
//! seed's program, which are made here.

use std::collections::BTreeMap;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{DefId, TyId, TyKind};

use super::{CountedSeed, Made};
use crate::lower::Cx;

impl Cx<'_> {
    /// The types of this program that `seed` names, by name: the one lowering uses of those
    /// spelled alike. A twin (`TyTable::twin`) is spelled as the type it stands for, and an
    /// object type as every other of its shape (`Cx::canon`): taking another one of them left
    /// the one lowering asks about uncounted, for a second pass to find.
    pub(super) fn seed_types(
        &mut self,
        seed: &CountedSeed,
        defs: &FxHashMap<String, DefId>,
    ) -> FxHashMap<String, TyId> {
        let proxies = (seed.proxies.iter()).flat_map(|p| p.types.iter().chain(&p.traced));
        let parts = seed.made.values().flat_map(|(_, parts)| parts);
        let tables = seed.iface_tables.iter().map(|(.., t)| t);
        let wanted: FxHashSet<&String> = (seed
            .types
            .iter()
            .flatten()
            .chain(proxies)
            .chain(seed.unseeded_types.iter().flatten())
            .chain(seed.traced.iter().flat_map(|t| t.types()))
            .chain(parts)
            .chain(tables))
        .collect();
        let named: Vec<(String, TyId)> = (0..self.types.len())
            .map(|i| TyId(i as u32))
            .filter(|&t| self.types.get(self.raw_kind(t)) == Some(t))
            .map(|t| (self.type_key(t), t))
            .filter(|(name, _)| wanted.contains(&name))
            .collect();
        let mut found: FxHashMap<String, TyId> = FxHashMap::default();
        for (name, t) in named {
            let t = self.canon(t);
            found.insert(name, t);
        }
        // A part may be one of them itself: until no more can be made.
        loop {
            let n = found.len();
            for (name, (what, parts)) in &seed.made {
                if found.contains_key(name) {
                    continue;
                }
                let parts: Option<Vec<TyId>> =
                    parts.iter().map(|p| found.get(p).copied()).collect();
                let kind = parts.and_then(|parts| self.made_kind(what, parts, defs));
                if let Some(kind) = kind {
                    let t = self.intern(kind);
                    let t = self.canon(t);
                    found.insert(name.clone(), t);
                }
            }
            if found.len() == n {
                return found;
            }
        }
    }

    /// The type that is `what` of `parts` in this program, if it is one.
    fn made_kind(
        &self,
        what: &Made,
        parts: Vec<TyId>,
        defs: &FxHashMap<String, DefId>,
    ) -> Option<TyKind> {
        Some(match (what, parts.as_slice()) {
            (Made::Class(name), _) => {
                let d = *defs.get(name)?;
                let velt_sema::hir::Def::Adt(a) = self.hir.def(d) else {
                    return None;
                };
                // The class may have other type parameters in this version.
                (a.generics as usize == parts.len()).then_some(())?;
                TyKind::Adt(d, parts)
            }
            (Made::Iface(name), _) => {
                let d = *defs.get(name)?;
                let velt_sema::hir::Def::Interface(i) = self.hir.def(d) else {
                    return None;
                };
                (i.generics as usize == parts.len()).then_some(())?;
                TyKind::Dyn(d, parts)
            }
            (Made::Array, &[e]) => TyKind::Array(e),
            (Made::Option(n), &[e]) => TyKind::Option(e, *n),
            (Made::Tuple, _) => TyKind::Tuple(parts),
            _ => return None,
        })
    }

    /// [`CountedSeed::made`] of `types`: those lowering made, and those among their parts.
    pub(super) fn made_types(
        &self,
        types: impl Iterator<Item = TyId>,
    ) -> BTreeMap<String, (Made, Vec<String>)> {
        let mut out = BTreeMap::new();
        let mut work: Vec<TyId> = types.collect();
        while let Some(t) = work.pop() {
            if (t.0 as usize) < self.hir.types().len() {
                continue;
            }
            let (what, parts) = match self.raw_kind(t) {
                TyKind::Adt(d, args) if !args.is_empty() => match self.seed_def_name(*d) {
                    Some(name) => (Made::Class(name), args.clone()),
                    None => continue,
                },
                TyKind::Dyn(d, args) => match self.seed_def_name(*d) {
                    Some(name) => (Made::Iface(name), args.clone()),
                    None => continue,
                },
                TyKind::Array(e) => (Made::Array, vec![*e]),
                TyKind::Option(e, n) => (Made::Option(*n), vec![*e]),
                TyKind::Tuple(es) => (Made::Tuple, es.clone()),
                _ => continue,
            };
            if let std::collections::btree_map::Entry::Vacant(e) = out.entry(self.type_key(t)) {
                e.insert((what, parts.iter().map(|&p| self.type_key(p)).collect()));
                work.extend(parts);
            }
        }
        out
    }
}
