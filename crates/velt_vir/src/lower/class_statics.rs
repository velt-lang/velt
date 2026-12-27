//! The static members of a class held as `any` (#5478): the member slots of a class object's type
//! (velt_sema `ctor_objects.rs`) ask the function the object keeps for them, its closure's capture
//! `ask` (velt_sema `class_statics.rs`), through std/lang/hooks/class_statics.velt. The object of
//! a class without static members is of another type, whose slots have nothing of this.

use velt_sema::hir::{Nothing, TyId, TyKind};

use super::any_member::{SLOT_APPLY, ST_OK, ST_UNSUPPORTED};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{FnLower, ScopeKind};
use crate::vir::{self, BlockId, Operand, Place, Proj, Terminator, Ty};

/// The keys std asks a class for its members with (std/lang/hooks/keys.velt `CLASS_MEMBERS`,
/// `CLASS_INHERITED`), which no program writes.
const STD_KEYS: [&str; 2] = ["\0members", "\0inherited"];

impl FnLower<'_, '_> {
    /// What the class object in `data` keeps to answer for its static members, borrowed; `None`
    /// for any other type, and for a class without static members.
    fn class_ask(&mut self, data: vir::Local, ty: TyId) -> Option<Place> {
        let tag = self.cx.class_object_tag(ty)?;
        let maker = self.class_maker(tag)?;
        let def = self.prelude_closure(maker)?;
        let k = self.capture_field(def, "ask")?;
        let vp = self.any_value_place(data, ty);
        let ea = self.cx.env_agg(def, &[]);
        let env = proj(&vp, Proj::Field(1));
        Some(proj(&proj(&env, Proj::Deref(Ty::Agg(ea))), Proj::Field(k)))
    }

    /// The hook that made the class objects of tag `tag` (`class_object_tag`); `None` for the
    /// `Number` kind's.
    pub(super) fn class_maker(&self, tag: TyId) -> Option<&'static str> {
        match self.cx.kind(tag) {
            TyKind::Bool => Some(velt_common::std_hook!(class_object_statics)),
            TyKind::Array(_) => Some(velt_common::std_hook!(class_object_methods)),
            TyKind::Str => Some(velt_common::std_hook!(class_object)),
            _ => None,
        }
    }

    /// Has the class object in `data` a static member `key`? The current block becomes the one
    /// where it has; returns its function and the block where it has not.
    fn class_static_found(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        ty: TyId,
    ) -> Option<(Place, BlockId)> {
        let ask = self.class_ask(data, ty)?;
        let (a, k) = (ty::Any::arg(self.addr(ask.clone())), self.key_share(key));
        let has = self.in_scope(|lw| hooks::class_static_has(lw, a, k).emit(lw).op());
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(has, yes, no);
        self.switch_to(yes);
        Some((ask, no))
    }

    /// The value of static member `key`, owned.
    fn class_static_value(&mut self, ask: Place, key: vir::Local) -> Operand {
        let (a, k) = (ty::Any::arg(self.addr(ask)), self.key_share(key));
        self.in_scope(|lw| hooks::class_static(lw, a, k).emit_std(lw))
    }

    /// In the `AnyGet` slot body: a static member of a class, answered here.
    pub(super) fn class_static_get(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        out: &Place,
        ty: TyId,
    ) {
        if let Some((ask, no)) = self.class_static_found(data, key, ty) {
            let v = self.class_static_value(ask, key);
            self.store(out.clone(), v);
            self.ret_status(ST_OK);
            self.switch_to(no);
        }
    }

    /// In the `AnyGet` slot body of a function that isn't a class with static members: `undefined`
    /// for the keys std asks any function with.
    pub(super) fn no_class_statics(&mut self, key: vir::Local, out: &Place) {
        if self.cx.std_used("classStatics") {
            let next = self.on_keys(key, STD_KEYS);
            self.any_nothing_into(Nothing::Undefined, out);
            self.ret_status(ST_OK);
            self.switch_to(next);
        }
    }

    /// In the `AnyCall` slot body: a static method of a class, or a function in a static field, is
    /// called through its own apply slot.
    pub(super) fn class_static_call(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let Some((ask, no)) = self.class_static_found(data, key, ty) else {
            return;
        };
        let v = self.class_static_value(ask, key);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let held = Place::local(self.copy_to_temp(v, avt));
        let (fd, fdesc) = self.any_parts(Operand::Copy(held.clone()), any);
        let [av, ac, ao] = [argv, argc, out].map(|l| Operand::Copy(Place::local(l)));
        let p = vec![Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr];
        let st = self.any_slot(fdesc, SLOT_APPLY, vec![fd, av, ac, ao], p);
        self.drop_glue(held, any);
        self.terminate(Terminator::Return(st));
        self.switch_to(no);
    }

    /// In the `AnySet` slot body: a static field of a class takes `v`, which the slot owns; a
    /// static method doesn't.
    pub(super) fn class_static_set(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        v: vir::Local,
        ty: TyId,
    ) {
        let Some((ask, no)) = self.class_static_found(data, key, ty) else {
            return;
        };
        let (a, k) = (ty::Any::arg(self.addr(ask)), self.key_share(key));
        let v = ty::Any::moved(Operand::Copy(Place::local(v)));
        let done = self.in_scope(|lw| hooks::class_static_set(lw, a, k, v).emit(lw).op());
        let (yes, refused) = (self.new_block(), self.new_block());
        self.branch(done, yes, refused);
        self.switch_to(yes);
        self.ret_status(ST_OK);
        self.switch_to(refused);
        self.ret_status(ST_UNSUPPORTED);
        self.switch_to(no);
    }

    /// In the `AnyHas` slot body: a static member of a class is there (`yes`); in `AnyDelete`'s, it
    /// can't be deleted.
    pub(super) fn class_static_in(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        ty: TyId,
        yes: i128,
    ) {
        if let Some((_, no)) = self.class_static_found(data, key, ty) {
            self.ret_status(yes);
            self.switch_to(no);
        }
    }

    /// The names of the static fields of the class object in `data`, a `string[]` of its own.
    pub(super) fn class_static_names(&mut self, data: vir::Local, ty: TyId) -> Option<Operand> {
        let ask = self.class_ask(data, ty)?;
        let a = ty::Any::arg(self.addr(ask));
        Some(self.in_scope(|lw| hooks::class_static_names(lw, a).emit_std(lw)))
    }

    /// The member name `key` points to, for a hook that takes it.
    fn key_share(&mut self, key: vir::Local) -> hooks::Own<ty::Str> {
        let st = self.cx.str_ty();
        let vt = self.cx.ty(st);
        let at = self.operand_place(Operand::Copy(Place::local(key)), Ty::Ptr);
        ty::Str::shared(proj(&at, Proj::Deref(vt)))
    }

    /// `f` in a scope of its own, which a hook call needs (glue bodies may have none).
    fn in_scope<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.push_scope(ScopeKind::Block);
        let r = f(self);
        self.pop_scope();
        r
    }
}
