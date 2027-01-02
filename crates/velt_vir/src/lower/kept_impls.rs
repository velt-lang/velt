//! What a save that adds implementations of interfaces changes for the functions that aren't lowered again.
//!
//! The kept numbers (velt_sema `kept_numbers.rs`) give an implementation the index it had, and a new one the
//! next after the end; one that is gone with its type stays in its place. So a kept function's tables and
//! tests hold, and what it may have asked is which implementations an interface has: who did is lowered again
//! (`About::Impls`). What of them all is in other answers is compared here.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, ImplDef, TyId, TyKind};

use super::Cx;

impl Cx<'_> {
    /// The interfaces that have more implementations than in `old`; why the program is lowered whole for one.
    pub(super) fn more_impls(&mut self, old: &hir::Program) -> Result<Vec<DefId>, String> {
        let hir = self.hir;
        let all = hir.all_impls(super::super::record::between());
        let new = &all[old.impls.len().min(all.len())..];
        if new.is_empty() {
            return Ok(vec![]);
        }
        let was =
            |d: DefId| (old.defs.get(d.0 as usize)).is_some_and(|d| !matches!(d, hir::Def::Absent));
        let mut more: Vec<DefId> = vec![];
        for (i, imp) in (old.impls.len() as u32..).zip(new) {
            let what = |what: &str| {
                let of = match hir.def(imp.iface) {
                    hir::Def::Interface(i) => i.name.as_str(),
                    _ => "an interface",
                };
                Err(format!("the edit adds an implementation of `{of}` {what}"))
            };
            // (Asked about a type, lowering remembers what it found.)
            match self.raw_kind(imp.ty) {
                TyKind::Adt(d, _) | TyKind::Closure(d) if !was(*d) => {}
                _ => return what("for a type that was there"),
            }
            if hir.extension_impls().contains_key(&i) {
                return what("by an `extend` block");
            }
            if self.is_adapter(imp.ty) {
                return what("for a value of the interface itself");
            }
            if was(imp.iface) && !more.contains(&imp.iface) {
                more.push(imp.iface);
            }
        }
        // `Cx::iface_slots`: the longest table.
        let slots = |p: &hir::Program, new: bool| {
            let of = (0u32..).zip(&p.impls);
            let of = of.filter(|(i, _)| new == (*i >= old.impls.len() as u32));
            let to = |i: &u32| p.upcast_impls.get(i).map_or(0, Vec::len);
            of.map(|(i, imp)| imp.methods.len() + to(&i)).max()
        };
        let now = hir.program(super::super::record::between());
        if slots(now, true) > slots(old, false) {
            return Err("the edit adds an interface with more methods than any had".into());
        }
        for &d in &more {
            let of = |impls: &'_ [ImplDef]| -> Vec<TyId> {
                impls
                    .iter()
                    .filter(|i| i.iface == d)
                    .map(|i| i.ty)
                    .collect()
            };
            let (had, adds) = (of(&old.impls), of(new));
            let differs = |what: &str| match hir.def(d) {
                hir::Def::Interface(i) => Err(format!("the edit changes {what} `{}`", i.name)),
                _ => Err(format!("the edit changes {what} an interface")),
            };
            if had.is_empty() {
                return differs("whether anything implements");
            }
            if !had.iter().any(|t| self.value_struct(*t))
                && adds.iter().any(|t| self.value_struct(*t))
            {
                return differs("whether a `struct` implements");
            }
            self.impl_indexes.remove(&d);
        }
        self.iface_impls = None;
        // How an interface's methods take what they are given is of all its implementations.
        let more_of: FxHashSet<DefId> = more.iter().copied().collect();
        let modes: Vec<_> = (self.dyn_modes_memo.iter())
            .filter(|((d, _), _)| more_of.contains(d))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        for ((d, slot), had) in modes {
            self.dyn_modes_memo.remove(&(d, slot));
            if self.dyn_modes(d, slot) != had {
                return Err("the edit changes what an interface's method may write".into());
            }
        }
        Ok(more)
    }
}
