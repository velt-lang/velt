//! Prototype (#5594, design B).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, TyId, TyKind};

use super::{Cx, FnLower};

static CARRIERS: std::sync::RwLock<Option<FxHashSet<usize>>> = std::sync::RwLock::new(None);

pub(super) fn find(p: &hir::Program) {
    let on = std::env::var_os("VELT_PROTO").is_some();
    *CARRIERS.write().unwrap() = on.then(|| velt_sema::hir::check_errors::check_carriers(p));
}

pub(super) fn carries(f: &hir::FnDef) -> bool {
    let c = CARRIERS.read().unwrap();
    c.as_ref()
        .is_some_and(|c| c.contains(&(std::ptr::from_ref(f) as usize)))
}

impl Cx<'_> {
    /// `TypeError`, when an error of a run-time check leaves `f`.
    pub(super) fn carried_error(&mut self, f: &hir::FnDef) -> Option<TyId> {
        if !carries(f) {
            return None;
        }
        let name = velt_common::std_item!(prelude_error, "TypeError");
        let i = (self.hir.all_defs().iter())
            .position(|d| matches!(d, hir::Def::Adt(a) if !a.absent && a.name == name))?;
        Some(self.intern(TyKind::Adt(hir::DefId(i as u32), vec![])))
    }
}

impl FnLower<'_, '_> {
    pub(super) fn carries_here(&self) -> bool {
        let d = self.cx.cur_def.map(|d| self.cx.hir.def(d));
        matches!(d, Some(hir::Def::Fn(f)) if carries(f))
    }
}
