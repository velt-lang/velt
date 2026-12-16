//! Properties `Object.defineProperty` added to an object through `object` or `any` (#2554;
//! rt_abi.md "Added properties"): std keeps them in a table keyed weakly by the object
//! (std/lang/hooks/added_props.velt, which velt_sema `body/expr/added_props.rs` calls). Where the
//! `AnyGet`, `AnySet`, `AnyHas`, `AnyCall` and `AnyDelete` slots of an object type find no member
//! of the key's name, they look the key up there by the object's data pointer, before what every
//! object has from `Object.prototype`: `x.k` reads the property, `x.k = v` writes it (Node's
//! `TypeError` when it is not writable), `x.k(...)` calls it, `delete x.k` removes it (Node's
//! `TypeError` when it is not configurable), `k in x` finds it, and `AnyTo`'s object fill
//! (any_object_fill.rs), which
//! reads each member through `AnyGet`, takes it. A program without such a call doesn't load the
//! table, and the slots are the ones they were before.

use super::any_member::{SLOT_APPLY, ST_OK};
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, BlockId, Operand, Place, Rvalue, Terminator, Ty};
use velt_sema::hir::TyId;

impl FnLower<'_, '_> {
    /// Does the program add properties to objects: did sema demand std's `addedIndex`
    /// (`Construct::AddedProps`)? Not whether the hook is there: a build by units loads every
    /// std hook, also for a unit of a program that adds none.
    pub(super) fn added_props(&self) -> bool {
        let index = velt_common::std_hooks::hook_index::added_index;
        self.cx.hir.hooks_demanded.contains(index)
    }

    /// Look `key` up among the properties added to the object at `data`: the current block
    /// becomes the one where it is there, with the object's address and the property's index;
    /// returns the block where it is not.
    fn added_find(&mut self, data: vir::Local, key: vir::Local) -> ((Operand, Operand), BlockId) {
        let obj = self.as_usize(Operand::Copy(Place::local(data)));
        let (o, k) = (
            ty::USize::arg(obj.clone()),
            ty::Str::arg(Operand::Copy(Place::local(key))),
        );
        self.push_scope(ScopeKind::Block);
        let i = hooks::added_index(self, Construct::AddedProps, o, k)
            .emit(self)
            .op();
        self.pop_scope();
        let i = self.rvalue_temp(Ty::I64, Rvalue::Use(i));
        let (found, absent) = (self.new_block(), self.new_block());
        let there = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, i.clone(), cint(-1, Ty::I64)),
        );
        self.branch(there, found, absent);
        self.switch_to(found);
        ((obj, i), absent)
    }

    /// In the `AnyGet` slot body of an object type, after its members: a share of the property
    /// `key` added to the object at `data` into `out`, if it has one; on in a new block if not.
    pub(super) fn added_get(&mut self, data: vir::Local, key: vir::Local, out: &Place) {
        let ((obj, i), absent) = self.added_find(data, key);
        let (o, i) = (ty::USize::arg(obj), ty::I64::arg(i));
        self.push_scope(ScopeKind::Block);
        let v = hooks::added_at(self, Construct::AddedProps, o, i).emit_std(self);
        self.pop_scope();
        self.store(out.clone(), v);
        self.ret_status(ST_OK);
        self.switch_to(absent);
    }

    /// In the `AnyCall` slot body of object type `ty`, after its members: `x.k(...)` of the
    /// property `key` added to the object at `data`, called through the value's own apply slot
    /// (as an `any` field is, any_glue.rs `any_call_body`) on a share that keeps it alive while it
    /// runs; the slot owns the arguments and writes `*out`. On in a new block if it has none.
    /// Nothing in a program that adds no properties.
    pub(super) fn added_call(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        if !self.added_props() {
            return;
        }
        let ((obj, i), absent) = self.added_find(data, key);
        let (o, i) = (ty::USize::arg(obj), ty::I64::arg(i));
        self.push_scope(ScopeKind::Block);
        let v = hooks::added_at(self, Construct::AddedProps, o, i).emit_std(self);
        self.pop_scope();
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let held = Place::local(self.copy_to_temp(v, vt));
        let (fd, fdesc) = self.any_parts(Operand::Copy(held.clone()), any);
        self.this_fn_method_call((&held, any, &fd, &fdesc), (data, argv, argc, out), ty);
        let a = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let a = vec![fd, a[0].clone(), a[1].clone(), a[2].clone()];
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(fdesc, SLOT_APPLY, a, p);
        self.drop_glue(held, any);
        self.terminate(Terminator::Return(st));
        self.switch_to(absent);
    }

    /// In the `AnyDelete` slot body of an object type, after its members: `delete x.k` of the
    /// property `key` added to the object at `data`. A configurable one is removed (`DEL_TRUE`);
    /// one that is not stops with Node's `TypeError` (modules and class bodies are strict code).
    /// On in a new block if it has none.
    pub(super) fn added_delete(&mut self, data: vir::Local, key: vir::Local, ty: TyId, yes: i128) {
        let ((obj, i), absent) = self.added_find(data, key);
        let (o, i) = (ty::USize::arg(obj), ty::I64::arg(i));
        self.push_scope(ScopeKind::Block);
        let ok = hooks::added_delete(self, Construct::AddedProps, o, i)
            .emit(self)
            .op();
        self.pop_scope();
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Use(ok));
        let (gone, fixed) = (self.new_block(), self.new_block());
        self.branch(ok, gone, fixed);
        self.switch_to(fixed);
        let name = self.object_name(ty);
        let k = Operand::Copy(Place::local(key));
        self.panic_with_key(
            "TypeError: Cannot delete property '",
            &k,
            &format!("' of #<{name}>"),
        );
        self.terminate(Terminator::Unreachable);
        self.switch_to(gone);
        self.ret_status(yes);
        self.switch_to(absent);
    }

    /// Node's name of an object of type `ty` in its `TypeError`s: the class, or `Object`.
    fn object_name(&self, ty: TyId) -> String {
        match self.cx.is_class(ty) {
            true => self.cx.type_name(ty),
            false => "Object".to_string(),
        }
    }

    /// In the `AnySet` slot body of object type `ty`, after its members: the value at `*v`
    /// (owned) written to the property `key` added to the object at `data`, if it has one; Node's
    /// `TypeError` when that property is not writable; on in a new block if it has none.
    pub(super) fn added_set(&mut self, data: vir::Local, key: vir::Local, v: vir::Local, ty: TyId) {
        let ((obj, i), absent) = self.added_find(data, key);
        let (o, i, val) = (
            ty::USize::arg(obj),
            ty::I64::arg(i),
            ty::Any::moved(Operand::Copy(Place::local(v))),
        );
        self.push_scope(ScopeKind::Block);
        let ok = hooks::added_put(self, Construct::AddedProps, o, i, val)
            .emit(self)
            .op();
        self.pop_scope();
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Use(ok));
        let (wrote, read_only) = (self.new_block(), self.new_block());
        self.branch(ok, wrote, read_only);
        self.switch_to(read_only);
        // Class bodies and modules are strict code: Node throws.
        let name = self.object_name(ty);
        let k = Operand::Copy(Place::local(key));
        self.panic_with_key(
            "TypeError: Cannot assign to read only property '",
            &k,
            &format!("' of object '#<{name}>'"),
        );
        self.terminate(Terminator::Unreachable);
        self.switch_to(wrote);
        self.ret_status(ST_OK);
        self.switch_to(absent);
    }

    /// In a transfer that copies the object `obj` of type `ty` to another thread
    /// (glue/transfer.rs `shared_copy`; the sending side still holds a reference, as it does for
    /// a local a task's closure captures or an argument of the task's call): stop when
    /// properties were added to it, which the copy would not have. Node's task would see them
    /// on the one object it shares. The message names a class, and an object type as an object
    /// (its type's text has braces and fields, which tell the reader nothing here).
    pub(in crate::lower) fn added_copy_refuse(&mut self, obj: Operand, ty: TyId) {
        let o = ty::USize::arg(self.as_usize(obj));
        self.push_scope(ScopeKind::Block);
        let has = hooks::added_any(self, Construct::AddedProps, o)
            .emit(self)
            .op();
        self.pop_scope();
        let has = self.rvalue_temp(Ty::Bool, Rvalue::Use(has));
        let (refuse, go) = (self.new_block(), self.new_block());
        self.branch(has, refuse, go);
        self.switch_to(refuse);
        let what = match self.cx.is_class(ty) {
            true => format!("a `{}`", self.cx.type_name(ty)),
            false => "an object".to_string(),
        };
        self.panic_msg(&format!(
            "{what} with properties `Object.defineProperty` added cannot be copied to another thread (`spawn`, a channel, `shared(...)` or a `Mutex`'s value): the copy would not have them; define the properties on the task that uses the object"
        ));
        self.terminate(Terminator::Unreachable);
        self.switch_to(go);
    }

    /// In the `AnyHas` slot body of an object type, after its members: `yes` when the object at
    /// `data` has a property `key` added; on in a new block if not.
    pub(super) fn added_has(&mut self, data: vir::Local, key: vir::Local, yes: i128) {
        let (_, absent) = self.added_find(data, key);
        self.ret_status(yes);
        self.switch_to(absent);
    }
}
