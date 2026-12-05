//! Calls to a class's hook methods from glue (`hir::AdtDef::to_string`, `to_json`, `inspect`):
//! `String(x)` calls `toString()`, `JSON.stringify` `toJSON()`, `console.log` `[INSPECT]()`.
//! Sema only records a method that cannot throw and takes no arguments but `this` (and the key,
//! for `toJSON(key)`); it gives other shapes an adapter of that form, which dispatches through
//! the vtable and passes the defaults (sema's `hooks.rs`). So a call is a plain call with the
//! object pointer as `this`, and its result an owned value the caller drops.

use velt_sema::hir::{self, AdtKind, DefId, PassMode, TyId, TyKind};

use super::glue::SLOT_TO_STRING;
use super::{ice, FnLower};
use crate::vir::{self, Operand, Place, Rvalue, Ty};

/// Which hook of a class.
#[derive(Clone, Copy)]
pub(super) enum Hook {
    ToString,
    ToJson,
    Inspect,
}

impl FnLower<'_, '_> {
    /// Class type `ty`'s method for `hook`, if it has one.
    pub(super) fn hook(&self, ty: TyId, hook: Hook) -> Option<DefId> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        if !self.cx.is_class(ty) {
            return None;
        }
        let a = self.cx.adt_def(d);
        match hook {
            Hook::ToString => a.to_string,
            Hook::ToJson => a.to_json,
            Hook::Inspect => a.inspect,
        }
    }

    /// The result type of hook method `m` called on a `cls` value.
    pub(super) fn hook_result(&mut self, m: DefId, cls: TyId) -> TyId {
        let targs = self.hook_targs(m, cls);
        let ret = self.cx.fn_def(m).ret;
        self.cx.subst(ret, &targs)
    }

    /// The type arguments of a call of `m` on a `cls` value: its class's, or none for a
    /// function taking the object (a compiler hook, velt_common `std_hooks.rs`).
    fn hook_targs(&mut self, m: DefId, cls: TyId) -> Vec<TyId> {
        match self.cx.fn_def(m).self_ty {
            Some(_) => self.cx.method_targs(m, cls),
            None => vec![],
        }
    }

    /// Call hook method `m` on the class object `obj` (of type `cls`), passing the string at
    /// `key` when it takes the key: the place of its owned result and the result's type. The
    /// caller drops the result (`drop_glue`) once it is used.
    pub(super) fn call_hook(
        &mut self,
        m: DefId,
        obj: Operand,
        cls: TyId,
        key: Option<&Place>,
    ) -> (Place, TyId) {
        let ret = self.hook_result(m, cls);
        let targs = self.hook_targs(m, cls);
        let modes: Vec<PassMode> = self.cx.fn_def(m).params.iter().map(|p| p.mode).collect();
        // A method that keeps `this` (`new BodyStream(this)`) takes it owned: give it a
        // reference of its own, as a call passing a borrowed value does.
        let obj = match modes.first() {
            Some(PassMode::Owned) => self.share_value(obj, cls),
            _ => obj,
        };
        let mut args = vec![obj];
        if let Some(&mode) = modes.get(1) {
            let key = key.unwrap_or_else(|| ice("toJSON hook called without its key"));
            let str_ = self.cx.str_ty();
            let a = match mode {
                PassMode::Owned => {
                    let v = self.share_value(Operand::Copy(key.clone()), str_);
                    let t = self.copy_to_temp(v, Ty::Agg(crate::vir::STR_AGG));
                    self.addr(Place::local(t))
                }
                _ => self.addr(key.clone()),
            };
            args.push(a);
        }
        let f = self.cx.func_for_direct(m, targs, self.mode);
        let abi = self.cx.ret_abi(ret, None);
        if let Some(reg) = abi.reg {
            let d = self.temp(Ty::V128);
            self.call(vir::Callee::Func(f), args, Some(Place::local(d)), false);
            let v = self.reg_value(d, reg);
            return (Place::local(v), ret);
        }
        if let Some(out) = abi.out {
            let tmp = self.temp(out);
            let a = self.addr(Place::local(tmp));
            args.push(a);
            self.call(vir::Callee::Func(f), args, None, false);
            return (Place::local(tmp), ret);
        }
        let d = self.temp(abi.ret);
        let dest = (abi.ret != Ty::Unit).then(|| Place::local(d));
        self.call(vir::Callee::Func(f), args, dest, false);
        (Place::local(d), ret)
    }

    /// Does a class that extends the class type `ty` declare a `toString()`, while `ty` has none
    /// (an override of one it has dispatches through the vtable)?
    fn subclass_to_string(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        if !self.cx.is_class(ty) || self.hook(ty, Hook::ToString).is_some() {
            return false;
        }
        if !self.cx.has_subclasses(d) || !self.cx.has_header(d) || self.cx.proxiable(ty) {
            return false;
        }
        if self.cx.lay.to_string_bases.is_none() {
            let bases = self.cx.to_string_bases();
            self.cx.lay.to_string_bases = Some(bases);
        }
        self.cx
            .lay
            .to_string_bases
            .as_ref()
            .is_some_and(|b| b.contains(&d))
    }

    /// `String(x)` of the class object at `place` (of type `ty`, without a `toString()`) when a
    /// subclass declares one: the object's class's, through its table (`SLOT_TO_STRING`, #4494),
    /// else `fallback` (`[object Object]`, or `console.log`'s inspection). False (nothing
    /// written) when no subclass declares one.
    pub(super) fn push_sub_to_string(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        fallback: impl FnOnce(&mut Self),
    ) -> bool {
        if !self.subclass_to_string(ty) {
            return false;
        }
        let (own, other, done) = (self.new_block(), self.new_block(), self.new_block());
        let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let vt = self.obj_vtable(obj.clone(), ty);
        let f = self.dispatch_class_glue(vt, SLOT_TO_STRING, ty);
        let has = self.non_null(f.clone());
        self.branch(has, own, other);
        self.switch_to(own);
        self.call_entry(f, vec![buf.clone(), obj], vec![Ty::Ptr, Ty::Ptr], Ty::Unit);
        self.goto(done);
        self.switch_to(other);
        fallback(self);
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// `Glue::ObjToString`: append `String(obj)` of the class object `obj` (of type `ty`, which
    /// has a `toString()`) to the string builder at `buf`.
    pub(super) fn obj_to_string_body(&mut self, buf: Operand, obj: vir::Local, ty: TyId) {
        if !self.push_to_string(&buf, &Place::local(obj), ty) {
            ice("String(x) glue of a class without a toString()");
        }
        self.terminate(vir::Terminator::Return(super::unit()));
    }
}

impl super::Cx<'_> {
    /// The classes some class of the program extending them declares a `toString()` in, the
    /// classes whose `String(x)` may dispatch to a subclass's (`SLOT_TO_STRING`).
    fn to_string_bases(&self) -> rustc_hash::FxHashSet<DefId> {
        let mut bases = rustc_hash::FxHashSet::default();
        for def in &self.hir.defs {
            let hir::Def::Adt(a) = def else { continue };
            if a.kind != AdtKind::Class || a.to_string.is_none() {
                continue;
            }
            let mut cur = a.base;
            // Bounded like the other walks up a class's bases.
            for _ in 0..64 {
                let Some(TyKind::Adt(b, _)) = cur.map(|t| self.kind(t)) else {
                    break;
                };
                if !bases.insert(b) {
                    break;
                }
                cur = self.adt_def(b).base;
            }
        }
        bases
    }
}
