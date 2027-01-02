//! Writes that no body names: through `any`, a record view or a proxy, whose trap is any code. Asked by
//! replaceable.rs of the fields that may get another value.

use super::replaceable::Scan;
use super::Cx;
use velt_sema::hir::{DefId, TyId, TyKind};

impl Cx<'_> {
    /// Can a write by a name only the program's run knows (through `any`, a record view or a proxy)
    /// reach a field of a value of type `base`? Of a class, only where an `any` holds an object of
    /// its hierarchy, or a proxy may stand for one.
    pub(super) fn written_by_name(&self, base: TyId) -> bool {
        let writes = self.boxing.any_writes.get() || self.boxing.any_try_writes.get();
        match self.class_root_of(base) {
            Some(root) => self.runs_traps(base) || writes && self.boxing.any_held.contains(&root),
            None => writes || self.has_proxies(),
        }
    }

    /// The root class of the hierarchy of the class type `t`.
    pub(super) fn class_root_of(&self, t: TyId) -> Option<DefId> {
        match self.raw_kind(self.ph_rep(t)) {
            TyKind::Adt(d, _) if self.is_class(t) => Some(self.class_root(*d)),
            _ => None,
        }
    }

    /// May reading or writing a value of type `t` run code: a proxy's trap, or a view's?
    pub(in crate::lower) fn runs_traps(&self, t: TyId) -> bool {
        self.proxiable(t) || self.record_view(t) || self.array_view(t) || self.tuple_view(t)
    }

    /// Has the program a value a trap may stand behind?
    fn any_traps(&self) -> bool {
        let b = &self.boxing;
        let views = [&b.array_views, &b.tuple_views, &b.record_views];
        self.has_proxies() || views.iter().any(|v| !v.is_empty())
    }

    /// Asked of a callee: whatever is done with a value a proxy may stand for may run any code.
    pub(super) fn scan_view(&mut self, t: TyId, s: &mut Scan) {
        if s.drops && !s.opaque {
            let t = self.subst(t, &s.targs);
            let t = match self.raw_kind(t) {
                TyKind::Option(x, _) => *x,
                _ => t,
            };
            s.opaque = match self.raw_kind(t) {
                TyKind::Param(_) => self.any_traps(),
                _ => self.runs_traps(t),
            };
        }
    }
}
