//! The types a seed names that lowering made, not the program's checking (`CountedSeed::made`): what
//! each is made of, by name, so that the next version of the program can make it again.

use std::collections::BTreeMap;

use rustc_hash::FxHashMap;
use velt_sema::hir::{Def, DefId, Nothing, TyId, TyKind};

use crate::lower::Cx;

/// What a type of [`CountedSeed::made`] is, of its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Made {
    /// The class of this name at its type arguments.
    Class(String),
    Array,
    Option(Nothing),
    Tuple,
    Promise,
    /// A function type, its parameters before its result and what it throws; whether the last
    /// parameter is a rest parameter.
    Function(bool),
    /// The value of this interface at its type arguments.
    Value(String),
    /// A type without parts, as the keys of closures have it (cycles_keys.rs).
    Plain(TyKind),
}

impl Cx<'_> {
    /// The type that is `what` of `parts` in this program, if it is one.
    pub(super) fn made_kind(
        &self,
        what: &Made,
        parts: Vec<TyId>,
        defs: &FxHashMap<String, Vec<DefId>>,
    ) -> Option<TyKind> {
        Some(match (what, parts.as_slice()) {
            (Made::Class(name), _) => {
                let &[d] = defs.get(name)?.as_slice() else {
                    return None;
                };
                let Def::Adt(a) = self.hir.def(d) else {
                    return None;
                };
                // The class may have other type parameters in this version.
                (a.generics as usize == parts.len()).then_some(())?;
                TyKind::Adt(d, parts)
            }
            (Made::Array, &[e]) => TyKind::Array(e),
            (Made::Option(n), &[e]) => TyKind::Option(e, *n),
            (Made::Tuple, _) => TyKind::Tuple(parts),
            (Made::Promise, &[t, e]) => TyKind::Promise(t, e),
            (Made::Function(rest), [params @ .., ret, throws]) => TyKind::FnPtr {
                params: params.to_vec(),
                ret: *ret,
                throws: *throws,
                rest: *rest,
            },
            (Made::Value(name), _) => {
                let &[d] = defs.get(name)?.as_slice() else {
                    return None;
                };
                let Def::Interface(i) = self.hir.def(d) else {
                    return None;
                };
                (i.generics as usize == parts.len()).then_some(())?;
                TyKind::Dyn(d, parts)
            }
            (Made::Plain(kind), []) => kind.clone(),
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
                TyKind::Adt(d, args) => match self.seed_def_name(*d) {
                    Some(name) => (Made::Class(name), args.clone()),
                    None => continue,
                },
                TyKind::Array(e) => (Made::Array, vec![*e]),
                TyKind::Option(e, n) => (Made::Option(*n), vec![*e]),
                TyKind::Tuple(es) => (Made::Tuple, es.clone()),
                TyKind::Promise(t, e) => (Made::Promise, vec![*t, *e]),
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    rest,
                } => {
                    let parts = params.iter().chain([ret, throws]).copied().collect();
                    (Made::Function(*rest), parts)
                }
                TyKind::Dyn(d, args) => match self.seed_def_name(*d) {
                    Some(name) => (Made::Value(name), args.clone()),
                    None => continue,
                },
                k @ (TyKind::Unit | TyKind::Never | TyKind::Error | TyKind::Bool | TyKind::Str) => {
                    (Made::Plain(k.clone()), vec![])
                }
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
