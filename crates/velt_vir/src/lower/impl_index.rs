//! The impls of an interface by the type they are for, for the conversions of an `any` to it
//! (any_iface.rs): each asks for every type an `any` may hold, a thousand in a large program, and
//! an interface may have hundreds of impls, few of them for the type asked about.
//!
//! An index is made once, so what it asks to be made is in the record of its first asker alone
//! (record.rs): a function that uses it is lowered in every build.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId, TyKind};

use super::Cx;

#[cfg(test)]
thread_local! {
    /// For the conversions of an `any` to an interface on this thread: the impls looked at and
    /// the types spelled (tests/impls_looked_at.rs).
    pub(crate) static IFACE_WORK: std::cell::Cell<[usize; 2]> =
        const { std::cell::Cell::new([0; 2]) };
}

/// Notes `impls` looked at and `types` spelled for a conversion of an `any` (tests only).
#[cfg(test)]
pub(super) fn iface_work(impls: usize, types: usize) {
    let [i, t] = IFACE_WORK.get();
    IFACE_WORK.set([i + impls, t + types]);
}

/// The impls of one interface that a value held as `any` can convert through, as indexes into
/// `Program::impls`, each list in program order.
#[derive(Default)]
pub(super) struct ImplIndex {
    /// Those without type parameters, by their type.
    exact: FxHashMap<TyId, Vec<u32>>,
    /// The generic ones, by what their type is an instance of.
    generic: FxHashMap<Head, Vec<u32>>,
    /// Has an `extend … implements` block an impl of it?
    pub(super) extended: bool,
}

/// What a generic impl's type is an instance of (`Cx::identity_instance`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Head {
    Adt(DefId),
    Array,
}

impl Head {
    fn of(kind: &TyKind) -> Option<Head> {
        match kind {
            TyKind::Adt(d, _) => Some(Head::Adt(*d)),
            TyKind::Array(_) => Some(Head::Array),
            _ => None,
        }
    }
}

impl Cx<'_> {
    /// The [`ImplIndex`] of `iface`, made once.
    pub(super) fn impl_index(&mut self, iface: DefId) -> Rc<ImplIndex> {
        super::record::own("the impls of an interface by their types");
        let impls = self.impls_of(iface);
        if let Some(index) = self.impl_indexes.get(&iface) {
            return index.clone();
        }
        let mut index = ImplIndex::default();
        for &j in impls.iter() {
            if self.hir.extension_impls().contains_key(&j) {
                index.extended = true;
                continue;
            }
            let imp = self.hir.imp(j);
            if self.is_adapter(imp.ty) || self.is_dynamic(imp.ty) {
                continue;
            }
            if imp.generics == 0 {
                // A value's type is canonical, its functions' types as found (can_throw/).
                let ty = self.canon(imp.ty);
                index.exact.entry(ty).or_default().push(j);
            } else if let Some(head) = Head::of(&self.kind(imp.ty)) {
                index.generic.entry(head).or_default().push(j);
            }
        }
        let index = Rc::new(index);
        self.impl_indexes.insert(iface, index.clone());
        index
    }

    /// [`Self::iface_impl_of`] among the impls of the type and its base classes: the first one,
    /// or one at the arguments `to` when the type has several (an object type converted to the
    /// interface at several arguments, velt_sema `object_ifaces.rs`).
    pub(super) fn own_iface_impl_of(
        &mut self,
        t: TyId,
        iface: DefId,
        to: &[TyId],
    ) -> Option<(u32, TyId, Vec<TyId>)> {
        let index = self.impl_index(iface);
        let mut cur = t;
        for _ in 0..64 {
            let kind = self.kind(cur);
            let exact = index.exact.get(&cur).map_or(&[][..], |v| v);
            let generic = Head::of(&kind).and_then(|h| index.generic.get(&h));
            let generic = generic.map_or(&[][..], |v| v);
            #[cfg(test)]
            iface_work(exact.len() + generic.len(), 0);
            let first = exact.first().copied();
            // A generic impl counts where it comes before every impl for this very type, else
            // only one of those at `to` or the first of them does.
            let mut fits = None;
            for &j in generic.iter().filter(|&&j| first.is_none_or(|f| j < f)) {
                let imp = self.hir.imp(j);
                let Some(xs) = self.identity_instance(imp.ty, imp.generics, cur) else {
                    continue;
                };
                let from: Vec<TyId> = (imp.iface_args.iter())
                    .map(|a| self.subst(*a, &xs))
                    .collect();
                if from.iter().all(|a| self.closed(*a, 0)) {
                    fits = Some((j, cur, from));
                    break;
                }
            }
            if fits.is_some() {
                return fits;
            }
            if let Some(first) = first {
                let mut args = |j: u32| -> Vec<TyId> {
                    let args = &self.hir.imp(j).iface_args;
                    args.iter().map(|a| self.canon(*a)).collect()
                };
                let at = exact.iter().find(|&&j| args(j) == to);
                let j = at.copied().unwrap_or(first);
                return Some((j, cur, args(j)));
            }
            let TyKind::Adt(d, xs) = kind else {
                return None;
            };
            match self.adt_def(d).base {
                Some(b) if self.is_class(cur) => cur = self.subst(b, &xs),
                _ => return None,
            }
        }
        None
    }
}
