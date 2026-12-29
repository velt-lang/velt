//! The implementation tables the trace glue compares an interface value's with
//! (`Boxing::iface_traced`), in a seed. In a program one has its implementation's number, which says
//! nothing in another program: an edit that adds an implementation, or takes one out, gives those after
//! it other numbers. So a seed has what the implementation is of, by name, and the next program looks
//! for its own.

use std::collections::BTreeSet;

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::names::Names;
use crate::lower::boxing::Boxing;
use crate::lower::{record, Cx};

/// The table of `ty`'s implementation of `iface` with the type arguments `args`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TableName {
    pub iface: String,
    pub args: Vec<String>,
    pub ty: String,
}

/// By interface, an implementation's number and the type.
type Tables = FxHashMap<DefId, Vec<(u32, TyId)>>;

impl Cx<'_> {
    pub(super) fn tables_named(&mut self, tables: &Tables, names: &Names) -> BTreeSet<TableName> {
        let mut named = BTreeSet::new();
        for (&d, of) in tables {
            let Some(iface) = self.seed_def_name(d, names) else {
                continue;
            };
            for &(i, t) in of {
                named.insert(TableName {
                    iface: iface.clone(),
                    args: self.table_args(i, t, names),
                    ty: self.seed_type_name(t, names),
                });
            }
        }
        named
    }

    fn table_args(&mut self, imp: u32, ty: TyId, names: &Names) -> Vec<String> {
        let args = self.impl_iface_args(imp, ty).into_iter();
        args.map(|a| self.seed_type_name(a, names)).collect()
    }

    /// Those of `tables` this program has an implementation for, by the types and definitions of these
    /// names. The pass finds any that is missing.
    pub(super) fn tables_of_seed(
        &mut self,
        tables: &BTreeSet<TableName>,
        tys: &FxHashMap<String, Vec<TyId>>,
        defs: &FxHashMap<String, Vec<DefId>>,
        names: &Names,
    ) -> Tables {
        let mut found = Tables::default();
        for table in tables {
            // A name that two have says neither.
            let (Some(&[d]), Some(&[t])) = (
                defs.get(&table.iface).map(Vec::as_slice),
                tys.get(&table.ty).map(Vec::as_slice),
            ) else {
                continue;
            };
            let mut of = vec![];
            for &i in self.impls_of(d).iter() {
                if self.implementor(i, t).is_some() && self.table_args(i, t, names) == table.args {
                    of.push(i);
                }
            }
            if let [i] = of[..] {
                found.entry(d).or_default().push((i, t));
            }
        }
        for of in found.values_mut() {
            of.sort_by_key(|&(i, t)| (i, t.0));
        }
        found
    }

    /// In a debug compiler: each of `tables`, which a pass begins with, is of an implementation this
    /// program has. A panic of its own, which a lowering from a seed doesn't pass over.
    pub(in crate::lower) fn check_tables(&mut self, b: &Boxing) {
        if !cfg!(debug_assertions) {
            return;
        }
        for (&d, of) in b.iface_traced.whole(record::between()) {
            for &(i, t) in of {
                let known = self.impls_of(d).contains(&i) && self.implementor(i, t).is_some();
                let ty = self.type_name(t);
                assert!(
                    known,
                    "ICE: `{ty}` has no implementation {i} of its interface"
                );
            }
        }
    }
}
