//! Calls to a class's hook methods from glue (`hir::AdtDef::to_string`, `to_json`, `inspect`):
//! `String(x)` calls `toString()`, `JSON.stringify` `toJSON()`, `console.log` `[INSPECT]()`.
//! Sema only records a method that cannot throw (but a `toJSON`, #4372) and takes no arguments
//! but `this` (and the key, for `toJSON(key)`); it gives other shapes an adapter of that form,
//! which dispatches through the vtable and passes the defaults (sema's `hooks.rs`). So a call is
//! a plain call with the object pointer as `this`, and its result an owned value the caller drops.

use velt_sema::hir::{self, AdtKind, DefId, PassMode, TyId, TyKind};

use super::glue::SLOT_TO_STRING;
use crate::lower::record::Overview;
use rustc_hash::{FxHashMap, FxHashSet};

use super::operand::proj;
use super::{cint, ice, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

/// What `Glue::ObjToString` returns: nothing written, the text written, the error thrown.
const TEXT_NONE: i128 = 0;
const TEXT_WRITTEN: i128 = 1;
const TEXT_THREW: i128 = 2;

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

    /// What hook method `m` throws, called on a `cls` value (only a `toJSON` throws).
    pub(super) fn hook_throws(&mut self, m: DefId, cls: TyId) -> Option<TyId> {
        let targs = self.hook_targs(m, cls);
        self.cx.fn_throws(m, &targs)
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
        let throws = self.cx.fn_throws(m, &targs);
        let f = self.cx.func_for_direct(m, targs, self.mode);
        if let Some(e) = throws {
            // A `toJSON` that throws, called where its error is caught (any_reflect.rs).
            // In code no one catches an error of (glue), it is uncaught.
            let nowhere = self.throws.is_none() && self.never_throws.is_none() && !self.in_try();
            if nowhere {
                self.push_scope(super::ScopeKind::Uncaught);
            }
            let v = self.finish_call(vir::Callee::Func(f), args, ret, Some(e));
            if nowhere {
                self.scopes.pop();
            }
            // The caller moves or drops the result, as one of a hook that throws nothing.
            if let Operand::Copy(p) = &v {
                self.take_temp(&p.clone());
            }
            return (self.place_of(v, ret), ret);
        }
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

    /// May the object of class type `ty` be of a subclass whose `String(x)` with `hint` (`true`:
    /// `"default"`, a `ConcatToString`) its table's `SLOT_TO_STRING` entry writes: one declaring
    /// a `toString()` that `ty` lacks, or for `"default"` one declaring a `valueOf()` (#4494)?
    /// An override of a hook `ty` has dispatches through the vtable.
    pub(super) fn subclass_text(&mut self, ty: TyId, hint: bool) -> bool {
        crate::lower::record::answer("subclass_text", (ty, hint), |o| {
            self.find_subclass_text(ty, hint, o)
        })
    }

    fn find_subclass_text(&mut self, ty: TyId, hint: bool, o: Overview<'_>) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        if !self.cx.is_class(ty) || (!hint && self.hook(ty, Hook::ToString).is_some()) {
            return false;
        }
        if !self.cx.has_subclasses(d) || !self.cx.has_header(d) {
            return false;
        }
        if self.cx.lay.text_bases.is_none() {
            let bases = self.cx.text_bases(o);
            self.cx.lay.text_bases = Some(bases);
        }
        let Some((to_string, value_of)) = self.cx.lay.text_bases.as_ref() else {
            return false;
        };
        to_string.contains(&d) || (hint && value_of.contains(&d))
    }

    /// `String(x)` of the class object at `place` (of type `ty`) when a subclass may write it
    /// otherwise ([`Self::subclass_text`]): the object's class's, through its table
    /// (`SLOT_TO_STRING`, #4494) with the hint `"default"` under a `ConcatToString`
    /// (`concat_hint`), else `fallback` (what `ty` writes: its `toString()`, `[object Object]`,
    /// or `console.log`'s inspection). False (nothing written) when no subclass may.
    pub(super) fn push_sub_to_string(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        fallback: impl FnOnce(&mut Self),
    ) -> bool {
        let hint = std::mem::take(&mut self.concat_hint);
        if !self.subclass_text(ty, hint) {
            return false;
        }
        let (own, other, done) = (self.new_block(), self.new_block(), self.new_block());
        let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
        let vt = match self.cx.proxiable(ty) {
            true => self.proxy_text_vtable(&obj, ty, other),
            false => self.obj_vtable(obj.clone(), ty),
        };
        let f = self.dispatch_class_glue(vt, SLOT_TO_STRING, ty);
        let has = self.non_null(f.clone());
        let called = self.new_block();
        self.branch(has, called, other);
        self.switch_to(called);
        let h = Operand::Const(Const::Bool(hint), Ty::Bool);
        let params = vec![Ty::Ptr, Ty::Ptr, Ty::Bool, Ty::Ptr];
        let (err, at) = self.text_error_slot(ty);
        let code = self.call_entry(f, vec![buf.clone(), obj, h, at], params, Ty::U8);
        let code = Operand::Copy(Place::local(self.copy_to_temp(code, Ty::U8)));
        let is = |lw: &mut Self, n| {
            let test = Rvalue::Binary(BinOp::Eq, code.clone(), cint(n, Ty::U8));
            lw.rvalue_temp(Ty::Bool, test)
        };
        self.text_threw(ty, err, |lw| is(lw, TEXT_THREW));
        let wrote = is(self, TEXT_WRITTEN);
        self.branch(wrote, own, other);
        self.switch_to(own);
        self.goto(done);
        self.switch_to(other);
        fallback(self);
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// The vtable of the object `obj` of the proxiable class `cls` (proxy_typed.rs), a proxy's
    /// its target's, whose methods run with the proxy as `this` (of a proxy of a proxy, the last
    /// target's, #6073); on to `other` for a proxy whose target is no `cls`.
    fn proxy_text_vtable(&mut self, obj: &Operand, cls: TyId, other: vir::BlockId) -> Operand {
        let out = Place::local(self.temp(Ty::Ptr));
        let (d, any) = match self.cx.kind(cls) {
            TyKind::Adt(d, _) => (d, self.cx.any_ty()),
            _ => ice("the text of a non-class"),
        };
        self.proxy_split(
            obj,
            |lw, u| {
                let pty = lw.cx.proxy_class_ty();
                let TyKind::Adt(pd, _) = lw.cx.kind(pty) else {
                    ice("the `Proxy` class");
                };
                let at = lw.copy_to_temp(u, Ty::Ptr);
                let (head, deeper, last) = (lw.new_block(), lw.new_block(), lw.new_block());
                lw.goto(head);
                lw.switch_to(head);
                let target = lw.proxy_hot_place(&Operand::Copy(Place::local(at)), pty, 0);
                let data = Operand::Copy(proj(&target, Proj::Field(0)));
                let proxy = lw.instance_test(&target, any, pd);
                lw.branch(proxy, deeper, last);
                lw.switch_to(deeper);
                lw.assign(Place::local(at), Rvalue::Use(data.clone()));
                lw.goto(head);
                lw.switch_to(last);
                let ok = lw.instance_test(&target, any, d);
                let own = lw.new_block();
                lw.branch(ok, own, other);
                lw.switch_to(own);
                let vt = lw.obj_vtable(data, cls);
                lw.assign(out.clone(), Rvalue::Use(vt));
            },
            |lw| {
                let vt = lw.obj_vtable(obj.clone(), cls);
                lw.assign(out.clone(), Rvalue::Use(vt));
            },
        );
        Operand::Copy(out)
    }

    /// `Glue::ObjToString`: append `String(obj)` of the class object `obj` (of type `ty`) to the
    /// string builder at `buf`, with the hint `"default"` when `hint` is true: what its
    /// `valueOf()` returns when it has one, else its `toString()`'s; with `"string"`, its
    /// `toString()`'s. Returns [`TEXT_NONE`], with nothing written, when it has no such hook
    /// (`"string"` of a class with only a `valueOf()`), and [`TEXT_THREW`] with the error in `*err`
    /// when that threw (text_errors.rs).
    pub(super) fn obj_to_string_body(
        &mut self,
        buf: Operand,
        obj: vir::Local,
        (hint, err): (Operand, Operand),
        ty: TyId,
    ) {
        self.text_catching(ty, (err, cint(TEXT_THREW, Ty::U8)), |lw| {
            lw.obj_text(buf, obj, hint, ty);
        });
    }

    fn obj_text(&mut self, buf: Operand, obj: vir::Local, hint: Operand, ty: TyId) {
        let place = Place::local(obj);
        let yes = cint(TEXT_WRITTEN, Ty::U8);
        let no = cint(TEXT_NONE, Ty::U8);
        let to_string_hook = self.hook(ty, Hook::ToString);
        let to_string = to_string_hook.is_some();
        if let Some(m) = self.value_of(ty) {
            let (by_value, other) = (self.new_block(), self.new_block());
            self.branch(hint, by_value, other);
            self.switch_to(by_value);
            self.proxy_text_get(obj, m, ty);
            self.push_value_of(&buf, &place, ty, m);
            self.terminate(vir::Terminator::Return(yes.clone()));
            self.switch_to(other);
        }
        if let Some(m) = to_string_hook {
            self.proxy_text_get(obj, m, ty);
        }
        let wrote = match to_string {
            true => self.push_to_string(&buf, &place, ty),
            false => false,
        };
        self.terminate(vir::Terminator::Return(if wrote { yes } else { no }));
    }

    /// The `valueOf()` of class type `ty`, its own or inherited, when it returns a number, a
    /// boolean or a string and takes nothing but `this`.
    pub(super) fn value_of(&mut self, ty: TyId) -> Option<DefId> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        let m = self.cx.value_of_method(d)?;
        let ret = self.hook_result(m, ty);
        matches!(
            self.cx.kind(ret),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
        )
        .then_some(m)
    }

    /// Append the text of what `valueOf()` `m` of the object at `place` (of type `ty`) returns.
    fn push_value_of(&mut self, buf: &Operand, place: &Place, ty: TyId, m: DefId) {
        let (res, rty) = self.call_hook(m, Operand::Copy(place.clone()), ty, None);
        match self.cx.kind(rty) {
            TyKind::Str => {
                let s = self.addr(res.clone());
                self.push_str(buf, s);
                self.drop_glue(res, rty);
            }
            _ => self.push_scalar(buf, Operand::Copy(res), rty),
        }
    }
}

impl super::Cx<'_> {
    /// The classes some class of the program extending them declares a `toString()` in, and
    /// those some class extending them declares a `valueOf()` in: the classes whose `String(x)`,
    /// and whose `String(x)` with the hint `"default"`, may dispatch to a subclass's
    /// (`SLOT_TO_STRING`).
    fn text_bases(&mut self, o: Overview<'_>) -> (FxHashSet<DefId>, FxHashSet<DefId>) {
        let (mut to_string, mut value_of) = (FxHashSet::default(), FxHashSet::default());
        for i in 0..self.hir.all_defs(o).len() {
            let c = DefId(i as u32);
            let hir::Def::Adt(a) = self.hir.def(c) else {
                continue;
            };
            if a.kind != AdtKind::Class {
                continue;
            }
            let own_value_of = self.value_of_fns(o).contains_key(&c);
            for (set, has) in [
                (&mut to_string, a.to_string.is_some()),
                (&mut value_of, own_value_of),
            ] {
                if !has {
                    continue;
                }
                let mut cur = self.adt_def(c).base;
                // Bounded like the other walks up a class's bases.
                for _ in 0..64 {
                    let Some(TyKind::Adt(b, _)) = cur.map(|t| self.kind(t)) else {
                        break;
                    };
                    if !set.insert(b) {
                        break;
                    }
                    cur = self.adt_def(b).base;
                }
            }
        }
        (to_string, value_of)
    }

    /// The `valueOf()` methods the program's classes declare (taking nothing but `this`), by
    /// class (built once).
    fn value_of_fns(&mut self, o: Overview<'_>) -> &FxHashMap<DefId, DefId> {
        if self.lay.value_of_fns.is_none() {
            // With one error type what one throws goes on from where the text is asked for.
            let any = self.hir.types().one_error.is_some();
            let mut fns = FxHashMap::default();
            for i in 0..self.hir.all_defs(o).len() {
                let m = DefId(i as u32);
                let hir::Def::Fn(f) = self.hir.def(m) else {
                    continue;
                };
                let Some(TyKind::Adt(c, _)) = f.self_ty.map(|t| self.kind(t)) else {
                    continue;
                };
                // (By units the class of a method nobody reaches may not be in the program.)
                let hir::Def::Adt(class) = self.hir.def(c) else {
                    continue;
                };
                if f.name.ends_with(".valueOf")
                    && f.params.len() == 1
                    && f.generics == class.generics
                    && !(f.is_async || f.is_generator)
                    && (any || (f.throws).is_none_or(|t| matches!(self.kind(t), TyKind::Never)))
                {
                    fns.insert(c, m);
                }
            }
            self.lay.value_of_fns = Some(fns);
        }
        self.lay.value_of_fns.get_or_insert_with(FxHashMap::default)
    }

    /// The `valueOf()` of class `d` (taking nothing but `this`), its own or the nearest base
    /// class's.
    pub(super) fn value_of_method(&mut self, d: DefId) -> Option<DefId> {
        crate::lower::record::answer("value_of_method", d, |o| self.find_value_of_method(d, o))
    }

    fn find_value_of_method(&mut self, d: DefId, o: Overview<'_>) -> Option<DefId> {
        let mut cur = Some(d);
        // Bounded like the other walks up a class's bases.
        for _ in 0..64 {
            let c = cur?;
            if let Some(&m) = self.value_of_fns(o).get(&c) {
                return Some(m);
            }
            cur = match self.adt_def(c).base.map(|t| self.kind(t)) {
                Some(TyKind::Adt(b, _)) => Some(b),
                _ => None,
            };
        }
        None
    }
}

impl super::Cx<'_> {
    /// Has class `d` (as the concrete class `cls`) a `valueOf()` returning a number, a boolean
    /// or a string, which the root of its hierarchy lacks, so a `+` of a base class may dispatch
    /// to it (`SLOT_TO_STRING`)?
    pub(super) fn value_of_below_base(&mut self, d: DefId, cls: TyId) -> bool {
        let Some(m) = self.value_of_method(d) else {
            return false;
        };
        if self.value_of_method(self.class_root(d)).is_some() {
            return false;
        }
        let targs = self.method_targs(m, cls);
        let ret = self.subst(self.fn_def(m).ret, &targs);
        matches!(
            self.kind(ret),
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str
        )
    }
}
