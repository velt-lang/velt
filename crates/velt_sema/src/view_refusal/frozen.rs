//! Which frozen objects keep a pair of types from being a view (`crate::view_refusal`): those whose
//! frozen mark a view's write doesn't test.

use super::Known;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::related;

impl Ctx<'_> {
    /// Does the program change an object otherwise than by a write of a member it notes: a `delete`,
    /// `Object.defineProperty`, a write to a record or `Object.assign` of one?
    pub(crate) fn changes_records_otherwise(&self) -> bool {
        let sites = &self.fn_sites;
        self.object_impls.views.deletes
            || self.added_props
            || sites.view_refusals
            || sites.record_views.has_uncounted()
    }

    /// The object types the program freezes values of, each as a write to any of its fields
    /// (`Views::writes`): a copy that is frozen leaves the object it was made of as it is (#8282).
    pub(crate) fn frozen_as_writes(&mut self) -> Vec<(Option<TyId>, String)> {
        let mut frozen = self.object_impls.views.frozen.clone();
        frozen.retain(|&t| self.may_be_freezable(t));
        let core = |t: TyId| (Some(self.view_core(t)), String::new());
        frozen.into_iter().map(core).collect()
    }

    /// May a value of type `t`, or one it holds, be one the program froze, of a type whose frozen
    /// objects a view would write (module docs)?
    pub(super) fn may_hold_frozen(&mut self, t: TyId, known: &mut Known) -> bool {
        let mut frozen = self.object_impls.views.frozen.clone();
        // An object of an object type keeps a mark, which a write through a view tests.
        frozen.retain(|&f| {
            let plain =
                matches!(self.ty.kind(self.view_core(f)), TyKind::Adt(_, args) if args.is_empty());
            !(plain && self.may_be_freezable(f))
        });
        if frozen.is_empty() {
            return false;
        }
        let mut is = |cx: &mut Ctx, x: TyId| {
            (frozen.iter()).any(|&f| related(cx, x, f) || cx.one_type(x, f))
        };
        known.frozen.holds(self, t, &mut is)
    }
}
