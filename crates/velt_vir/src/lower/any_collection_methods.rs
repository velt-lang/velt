//! A method of a `Map` or a `Set` read as a value through `any` (#6898): `Reflect.get(target, key)`
//! and `target[key]`, which a proxy's `get` trap binds to its target. In a program that has loaded
//! `Proxy` and whose own code calls `bind`, `call` or `apply` through `any` (velt_sema
//! `FN_METHODS`), std's hook `collectionMethod` gives it (std/lang/proxy/collection.velt). In any
//! other program it is read as before.

use velt_sema::hir::DefId;

use super::any_member::ST_OK;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::FnLower;
use crate::vir::{self, Const, Operand, Place, Rvalue, Ty};

const HOOK: &str = velt_common::std_hook!(collection_method);
pub(super) const MAP: &str = "std/prelude/map::Map";
pub(super) const SET: &str = "std/collections/set::Set";

/// The methods both have (their iterator method is `entries` or `values`).
const BOTH: [&str; 8] = [
    "has",
    "delete",
    "clear",
    "forEach",
    "keys",
    "values",
    "entries",
    "[Symbol.iterator]",
];
/// Those of a `Map` alone.
const OF_MAP: [&str; 2] = ["get", "set"];
/// Those of a `Set` alone.
const OF_SET: [&str; 1] = ["add"];

impl FnLower<'_, '_> {
    /// In the `AnyGet` slot of the class `d`: when it is `Map`, `Set` or a class that extends one
    /// and the key names a method of theirs, that method's value into `out` (module docs).
    /// Continues in the block for another key.
    pub(super) fn collection_method(&mut self, key: vir::Local, out: &Place, d: DefId) {
        let root = self.cx.class_root(d);
        let set = match self.cx.adt_def(root).name.as_str() {
            MAP => false,
            SET => true,
            _ => return,
        };
        if !self.cx.std_used(velt_sema::FN_METHODS) || self.cx.std_hook_if_loaded(HOOK).is_none() {
            return;
        }
        let own: &[&str] = if set { &OF_SET } else { &OF_MAP };
        for name in own.iter().chain(&BOTH) {
            let next = self.on_key(key, name);
            let str_ty = self.cx.str_ty();
            let kp = self.deref_param(key, str_ty);
            let set = ty::Bool::arg(Operand::Const(Const::Bool(set), Ty::Bool));
            let r = hooks::collection_method(self, set, ty::Str::shared(kp)).emit_std(self);
            self.assign(out.clone(), Rvalue::Use(r));
            self.ret_status(ST_OK);
            self.switch_to(next);
        }
    }
}
