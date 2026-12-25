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

use super::any_member::ST_OK;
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
        self.cx.hir.hooks_demanded().contains(index)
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
        (data, desc): (vir::Local, Operand),
        (key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local),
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
        self.call_held_on((held, any), (data, desc), (argv, argc, out));
        self.switch_to(absent);
    }

    /// In the `AnyDelete` slot body of an object type, after its members: `delete x.k` of the
    /// property `key` added to the object at `data`. A configurable one is removed (`DEL_TRUE`);
    /// one that is not answers `DEL_FALSE`, and the delete site throws Node's `TypeError` (strict
    /// code). On in a new block if it has none.
    pub(super) fn added_delete(&mut self, data: vir::Local, key: vir::Local, yes: i128) {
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
        // Not configurable: the delete answers false, and the program's delete site throws
        // Node's `TypeError` (velt_sema `proxy.rs`), where its `catch` takes it.
        self.switch_to(fixed);
        self.ret_status(super::any_delete::DEL_FALSE);
        self.switch_to(gone);
        self.ret_status(yes);
        self.switch_to(absent);
    }

    /// What Node's `TypeError` for a write of a property that can't be written says after its
    /// name, of an object of type `ty`: the class, or `Object`.
    pub(super) fn read_only_end(&self, ty: TyId) -> String {
        let name = match self.cx.is_class(ty) {
            true => self.cx.type_name(ty),
            false => "Object".to_string(),
        };
        format!("' of object '#<{name}>'")
    }

    /// In the `AnySet` slot body of object type `ty`, after its members: the value at `*v`
    /// (owned) written to the property `key` added to the object at `data`, if it has one; Node's
    /// `TypeError` when that property is not writable; on in a new block if it has none.
    /// `after` is the address of the message's end ([`Self::read_only_end`]).
    pub(super) fn added_set(
        &mut self,
        (data, key, v): (vir::Local, vir::Local, vir::Local),
        after: Operand,
    ) {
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
        let k = Operand::Copy(Place::local(key));
        let before = "TypeError: Cannot assign to read only property '";
        // The process ends: the text is never freed.
        let (_, all, _) = self.key_message_to(before, &k, after);
        self.panic_call(all);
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
