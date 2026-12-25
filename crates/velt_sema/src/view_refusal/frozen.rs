//! Which frozen objects keep a pair of types from being a view (`crate::view_refusal`): those whose
//! frozen mark a view's write doesn't test.

use super::Known;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::related;

impl Ctx<'_> {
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
