//! The entries of std's prebuilt object (velt_common `std_hooks/prebuilt.rs` "Entries").

use velt_sema::hir::{DefId, FnDef};

use super::{Cx, Work};
use crate::vir::{Function, Linkage, Ty};

/// What the symbol of an entry starts with, before the function's own.
pub const PREFIX: &str = "velt_obj_";

impl Cx<'_> {
    /// Queues every function that can be an entry (`LowerOptions::entries`).
    pub(super) fn seed_entries(&mut self) {
        let entries: Vec<DefId> = (0..self.hir.all_defs(super::record::between()).len() as u32)
            .map(DefId)
            .filter(|&d| self.hir.is_object_entry(d))
            .collect();
        for d in entries {
            self.func(Work::Fn(d, vec![]));
            if self.tracks_caller(d) {
                self.func(Work::Tracked(d, vec![], super::srcloc::ARG_LOC));
            }
        }
    }

    /// The declaration of entry `f`, which std's prebuilt object defines: of the instance its
    /// callers pass their call site (`sites`) or the plain one.
    pub(super) fn declare_entry(&mut self, f: &FnDef, sites: bool) -> Function {
        let mut params: Vec<Ty> = (f.params.iter())
            .map(|p| match self.ty(p.ty) {
                Ty::Agg(_) => Ty::Ptr,
                t => t,
            })
            .collect();
        if sites {
            params.push(Ty::Ptr);
        }
        let abi = self.ret_abi(f.ret, None);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        let own = crate::mangle::mangle(&f.name);
        let site = if sites { "_LA" } else { "" };
        Function::new(
            format!("{PREFIX}{own}{site}"),
            params,
            abi.ret,
            Linkage::Import,
        )
    }
}
