//! How what may take part in a cycle is named, and the report of it (`VELT_DEBUG_COUNTED=1`).

use velt_sema::hir::{DefId, TyId, TyKind};

use super::cycles::Node;
use super::cycles_keys::CycleKey;
use crate::lower::Cx;

impl Cx<'_> {
    /// How a node of the ownership graph is named in a witness cycle.
    pub(super) fn node_name(&mut self, n: &Node) -> String {
        match n {
            Node::Ty(t) => match self.kind(*t) {
                TyKind::Adt(d, _) if self.is_class(*t) => self.class_name(d),
                _ => self.type_name(*t),
            },
            Node::Closures(k) => self.closure_set_name(k),
            Node::Iface(t) => format!("`{}` interface values", self.type_name(*t)),
            Node::Dynamics => "dynamic values".into(),
            Node::Below(d) => self.class_name(*d),
        }
    }

    /// Display names of the cycle-capable blocks, a line of sites per entry (cycles_sites.rs)
    /// and a shortest cycle per component (`VELT_DEBUG_COUNTED=1`).
    pub(in crate::lower) fn cycle_report(&mut self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let mark = self.unreduced.len();
        let out = self.cycle_report_lines();
        // Like the analysis, the report adds no error (`cycle_analysis`).
        self.unreduced.truncate(mark);
        out
    }

    fn cycle_report_lines(&mut self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let (c, witnesses, _) = self.cycle_analysis(true);
        let mut names: Vec<String> = c.roots.iter().map(|&d| self.class_name(d)).collect();
        let tys: Vec<TyId> = c.tys.iter().copied().collect();
        names.extend(tys.into_iter().map(|t| self.type_name(t)));
        let keys: Vec<Option<CycleKey>> = c.closures.iter().cloned().collect();
        names.extend(keys.iter().map(|k| self.closure_set_name(k)));
        names.extend(c.ifaces.iter().map(|&d| self.iface_entry_name(d)));
        if c.dynamics {
            names.push("dynamic values".into());
        }
        names.sort();
        let sites = self.cycle_site_lines(&c);
        (names, sites, witnesses)
    }

    /// How the boxes of interface `d`'s values are named.
    pub(in crate::lower) fn iface_entry_name(&self, d: DefId) -> String {
        format!("`{}` interface values", self.adt_or_iface_name(d))
    }

    /// `class Name` of the class `d`.
    pub(in crate::lower) fn class_name(&self, d: DefId) -> String {
        format!("class {}", self.adt_or_iface_name(d))
    }

    /// The name of the class or interface `d`.
    fn adt_or_iface_name(&self, d: DefId) -> String {
        match self.hir.def(d) {
            velt_sema::hir::Def::Adt(a) => a.name.to_string(),
            velt_sema::hir::Def::Interface(i) => {
                crate::lower::keys::shown_name(&i.name).to_string()
            }
            _ => "?".into(),
        }
    }

    /// How the environments of key `k` are named.
    pub(in crate::lower) fn closure_set_name(&mut self, k: &Option<CycleKey>) -> String {
        match k {
            Some(CycleKey::Fixed(params, ret, throws, rest)) => {
                let t = self.intern(TyKind::FnPtr {
                    params: params.clone(),
                    ret: *ret,
                    throws: *throws,
                    rest: *rest,
                });
                format!("closure environments of `{}`", self.type_name(t))
            }
            Some(CycleKey::Generic(d)) => format!(
                "closure environments of generic `{}`",
                self.adt_or_iface_name(*d)
            ),
            None => "closure environments of generic closures".into(),
        }
    }
}
