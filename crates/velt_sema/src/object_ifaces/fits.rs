//! May an object be an interface, by its members' names (`crate::object_ifaces`)? The test before
//! the types are compared.

use crate::ctx::Ctx;
use crate::hir::{DefId, TyKind};

impl Ctx<'_> {
    /// May an object literal the program converts to `any` be an `iface`, by its members' names?
    pub(crate) fn any_source_may_fill(&self, iface: DefId) -> bool {
        (self.object_impls.sources.iter()).any(|s| match *self.ty.kind(*s) {
            TyKind::Adt(d, _) => self.may_fill(d, iface),
            TyKind::Dyn(have, _) => {
                self.literal_ifaces.contains(&have) && self.has_members_of(have, iface)
            }
            _ => false,
        })
    }

    /// Has object type `d` a field for each member of `iface` (but optional fields)? The
    /// test by name, before the types.
    pub(super) fn may_fill(&self, d: DefId, iface: DefId) -> bool {
        let (Some(i), Some(a)) = (self.iface(iface), self.adt(d)) else {
            return false;
        };
        let has = |n: &str| a.fields.iter().any(|f| f.name == n);
        (i.methods.iter()).all(|m| has(m.name.strip_prefix("set ").unwrap_or(&m.name)))
            && (self.holds_as_view(iface, has))
                .unwrap_or_else(|| i.fields.iter().all(|f| f.optional || has(&f.name)))
    }
}
