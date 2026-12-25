//! The calls of std's table of live views (std/lang/hooks/views.velt, #2196; rt_abi.md "Views"):
//! the live view of each object (typed proxies' views, any_view.rs; record views, record_view.rs)
//! and of each array per view type (array_view.rs), so that converting an object again while its
//! view lives gives that view.
//!
//! Sema demands the hooks where live code may make a view (`Construct::View`, velt_sema
//! `lazy_std`): a conversion that makes one calls them unconditionally, so a view made where they
//! were not demanded is an internal error naming the construct. A view's drop and transfer glue
//! call them only where they were demanded ([`FnLower::views_on`]): elsewhere no view was ever
//! made, and the glue of a type that could hold one (the `Proxy` class's drop in a program with
//! std read up front) has nothing to remove.

use velt_common::std_hooks::hook_index;

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{Cx, FnLower};
use crate::vir::{Operand, Place, Rvalue, Ty};

impl Cx<'_> {
    /// May a type the program converts an `any` to be a view type: did sema demand the table of
    /// views, and did it check the hook `new` that makes the view? With std read up front (a build
    /// by units, `VELT_EAGER_STD`) every hook is loaded, and the glue of std code the program never
    /// calls may convert an `any` too; where sema demanded no table, or left the view's hooks
    /// unchecked (velt_sema `lazy_std` `RECORD_HOOKS`, which a program whose own code converts
    /// nothing to a record doesn't check), no view is made, as where std is loaded on demand and
    /// the hook isn't there. A view made of unchecked hooks would call their stubs, whose
    /// parameters keep the modes they were declared with (#5000).
    pub(in crate::lower) fn views_demanded(&self, new: &str) -> bool {
        (self.hir.hooks_demanded()).contains(hook_index::view_get)
            && self.std_hook_live(new).is_some()
    }
}

impl FnLower<'_, '_> {
    /// Can a view exist where this runs: did sema demand the table, and does the program have it?
    pub(in crate::lower) fn views_on(&mut self) -> bool {
        let get = velt_common::std_hook!(view_get);
        (self.cx.hir.hooks_demanded()).contains(hook_index::view_get)
            && self.cx.std_hook_if_loaded(get).is_some()
    }

    /// Into `dest` (a pointer): the live view of the object keyed `key`, not counted, or null.
    pub(in crate::lower) fn view_get(&mut self, key: Operand, dest: Place) {
        let key = ty::USize::arg(self.as_usize(key));
        let v = hooks::view_get(self, Construct::View, key).emit(self).op();
        let v = self.cast_to(v, Ty::U64, Ty::Ptr);
        self.assign(dest, Rvalue::Use(v));
    }

    /// `view` is the live view of the object keyed `key`, unless it has one.
    pub(in crate::lower) fn view_put(&mut self, key: Operand, view: Operand) {
        let (key, view) = (self.as_usize(key), self.as_usize(view));
        let (key, view) = (ty::USize::arg(key), ty::USize::arg(view));
        _ = hooks::view_put(self, Construct::View, key, view).emit(self);
    }

    /// The entry of the object keyed `key` goes, if it is `view`'s.
    pub(in crate::lower) fn view_remove(&mut self, key: Operand, view: Operand) {
        let (key, view) = (self.as_usize(key), self.as_usize(view));
        let (key, view) = (ty::USize::arg(key), ty::USize::arg(view));
        _ = hooks::view_remove(self, Construct::View, key, view).emit(self);
    }

    /// Into `dest` (a pointer): the live view of type number `ty` of the array whose data is
    /// `arr` (its box), not counted, or null.
    pub(in crate::lower) fn array_view_get(
        &mut self,
        c: Construct,
        arr: Operand,
        tyn: Operand,
        dest: Place,
    ) {
        let arr = ty::USize::arg(self.as_usize(arr));
        let v = hooks::array_view_get(self, c, arr, ty::U64::arg(tyn));
        let v = v.emit(self).op();
        let v = self.cast_to(v, Ty::U64, Ty::Ptr);
        self.assign(dest, Rvalue::Use(v));
    }

    /// The box `view` is the live view of type number `ty` of the array whose data is `arr`,
    /// unless it has one of that type.
    pub(in crate::lower) fn array_view_put(
        &mut self,
        c: Construct,
        arr: Operand,
        tyn: Operand,
        view: Operand,
    ) {
        let (arr, view) = (self.as_usize(arr), self.as_usize(view));
        let (arr, view) = (ty::USize::arg(arr), ty::USize::arg(view));
        _ = hooks::array_view_put(self, c, arr, ty::U64::arg(tyn), view).emit(self);
    }

    /// The entry of type number `tyn` of the object keyed `obj` goes, if it is the record view
    /// `view` (record_view.rs).
    pub(in crate::lower) fn record_view_remove(
        &mut self,
        obj: Operand,
        tyn: Operand,
        view: Operand,
    ) {
        let (obj, view) = (self.as_usize(obj), self.as_usize(view));
        let (obj, view) = (ty::USize::arg(obj), ty::USize::arg(view));
        let tyn = ty::U64::arg(tyn);
        _ = hooks::record_view_remove(self, Construct::View, obj, tyn, view).emit(self);
    }

    /// The entry of type number `ty` of the array whose data is `arr` goes, if its box holds
    /// the view object `object` (untagged).
    pub(in crate::lower) fn array_view_remove(
        &mut self,
        c: Construct,
        arr: Operand,
        tyn: Operand,
        object: Operand,
    ) {
        let (arr, object) = (self.as_usize(arr), self.as_usize(object));
        let (arr, object) = (ty::USize::arg(arr), ty::USize::arg(object));
        let tyn = ty::U64::arg(tyn);
        _ = hooks::array_view_remove(self, c, arr, tyn, object).emit(self);
    }

    /// The call that marks the way into a versioned loop's original as rare (view_unswitch/mod.rs).
    pub(in crate::lower) fn view_cold(&mut self, c: Construct) {
        _ = hooks::view_cold(self, c).emit(self);
    }

    /// The function [`FnLower::view_cold`] calls, asked for now so that it has the id it would
    /// have had (deferred_versions.rs).
    pub(in crate::lower) fn declare_view_cold(&mut self) {
        let name = velt_common::std_hook!(view_cold);
        let Some(def) = self.cx.std_hook_if_loaded(name) else {
            super::ice("std hook `viewCold` missing for a view loop's version");
        };
        _ = self.cx.func_for_direct(def, vec![], self.mode);
    }
}
