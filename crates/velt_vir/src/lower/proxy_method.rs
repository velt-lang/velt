//! Method calls through a typed proxy whose handler has a `get` trap (issue #823;
//! hir_encodings.md "Proxy and Reflect"). JavaScript evaluates `s.m(a)` as "read `m` from `s`,
//! then call what was read with `this` = `s`": on a proxy, the read runs
//! `get(target, "m", proxy)` before the arguments are evaluated. The usual trap forwards with
//! `Reflect.get(target, key, receiver)` (sigx's `signal()`, Vue's `reactive()`), which gives the
//! target's method, and the call then runs that method with `this` the proxy.
//!
//! So, in a program with proxiable types:
//! - a method read as a value through `any` (`AnyGet` of a method name) is a function value
//!   whose code is the method's *unbound* thunk (`ThunkKind::Unbound`) and whose env is one
//!   static object with null drop and clone entries (`unbound_env`), the mark
//!   `Intrinsic::AnyUnboundMethod` reads. Called on its own it throws a `TypeError` (it has no
//!   `this`), but it identifies the method;
//! - a method call on a proxiable class tests the receiver's tag. A proxy whose handler has a
//!   `get` trap runs it for the method's name, and the answer must be that method read as a
//!   value (the instance the call would run: one candidate for a direct call; for a virtual
//!   call, the instance the target's vtable entry holds). The method then runs with `this` the
//!   proxy, as without a `get` trap (proxy_typed.rs). Any other answer is a `TypeError` naming
//!   #823 for now, never a call that skips the trap.
//!
//! Programs without proxiable types read a method through `any` as before (not supported
//! yet) and their calls are unchanged.

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::any_member::ST_CLASS_CALL;
use super::any_proxy::ProxyKey;
use super::any_ready::Ready;
use super::glue::VtableKey;
use super::operand::proj;
use super::{cfunc, cint, Cx, FnLower, ScopeKind, ThunkKind, Work};
use crate::vir::{
    self, BinOp, Callee, Const, Operand, Place, Proj, Rvalue, StaticData, StaticId, Terminator, Ty,
};

/// What a call of a method read as a value, without its object, says.
const METHOD_VALUE_CALL: &str =
    "TypeError: calling a method read as a value is not supported yet (#823)";

impl Cx<'_> {
    /// The function type of the method `def<targs>` read as a value, or `None` when no such value is
    /// made (generic, a generator). The value only tells which method it is, and its code never calls it
    /// (module docs), so it doesn't have the method's own type: that one's parameters and result would
    /// all get the glue of what an `any` holds, for every method of every class an `any` may reach.
    /// It is `() => void` for all.
    pub(super) fn method_value_ty(&mut self, def: DefId, targs: &[TyId]) -> Option<TyId> {
        let f = self.fn_def(def);
        if f.generics as usize > targs.len() || f.is_generator || f.params.is_empty() {
            return None;
        }
        let (ret, _) = self.call_sig(f);
        let ret = self.subst(ret, targs);
        if !self.any_boxable(ret) {
            return None;
        }
        let (ret, throws) = (self.intern(TyKind::Unit), self.intern(TyKind::Never));
        Some(self.intern(TyKind::FnPtr {
            params: vec![],
            ret,
            throws,
            rest: false,
        }))
    }

    /// The code of a method read as a value (`ThunkKind::Unbound`), of the type every one has
    /// ([`Self::method_value_ty`]): one of its own for each method, as its address tells which it is.
    /// It stops, as there is no `this`: a call through `any` throws before it comes here
    /// (`method_value_call`), one through a function type comes.
    pub(super) fn unbound_thunk(&mut self, def: DefId, targs: &[TyId]) -> vir::Function {
        let name = self.fn_def(def).name.clone();
        let mut lw = FnLower::bare(self, targs.to_vec());
        lw.new_local(Ty::Ptr, Some("env".into()));
        let sym = format!("_Gthunk_unbound_{}", lw.cx.instance_symbol(&name, targs));
        lw.panic_msg(METHOD_VALUE_CALL);
        lw.terminate(Terminator::Unreachable);
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// The method instances a virtual call at `slot` on a value of class `cls` may run: the
    /// entry of `cls` and of every class without type arguments in its hierarchy.
    fn proxy_slot_cands(&mut self, cls: TyId, slot: u32) -> Vec<(DefId, Vec<TyId>)> {
        let TyKind::Adt(d, _) = self.kind(cls) else {
            return vec![];
        };
        let root = self.class_root(d);
        let mut tys = vec![cls];
        for i in 0..self.hir.all_defs().len() as u32 {
            let x = DefId(i);
            let class = matches!(self.hir.def(x), hir::Def::Adt(a)
                if a.kind == AdtKind::Class && a.generics == 0);
            if class && x != d && self.class_root(x) == root {
                tys.push(self.intern(TyKind::Adt(x, vec![])));
            }
        }
        let mut out: Vec<(DefId, Vec<TyId>)> = vec![];
        for t in tys {
            let TyKind::Adt(x, _) = self.kind(t) else {
                continue;
            };
            let Some(&m) = self.adt_def(x).vtable.get(slot as usize) else {
                continue;
            };
            let targs = self.method_targs(m, t);
            if !out.contains(&(m, targs.clone())) {
                out.push((m, targs));
            }
        }
        out
    }
}

impl FnLower<'_, '_> {
    /// `AnyGet` of the method `r` on a class object: in a program with proxiable types, the
    /// method read as a value (module docs) into `out`. `false` when none is made.
    pub(super) fn method_value_into(&mut self, r: &Ready, out: &Place) -> bool {
        if !self.cx.has_proxies() {
            return false;
        }
        let Some(fty) = self.cx.method_value_ty(r.def, &r.targs) else {
            return false;
        };
        let code = self
            .cx
            .func(Work::Thunk(ThunkKind::Unbound, r.def, r.targs.clone()));
        let ca = self.cx.closure_agg();
        let env = self.unbound_env();
        let v = self.rvalue_temp(Ty::Agg(ca), Rvalue::Aggregate(ca, vec![cfunc(code), env]));
        self.any_box_into(v, fty, out);
        true
    }

    /// In the apply slot of the function value at `fp` (of type `fty`): when it is a method read as a
    /// value, called without its object, the arguments dropped, the message into `*out` and
    /// `ST_CLASS_CALL`, for the caller to throw (any_not_fn.rs `class_call_check`). Goes on for
    /// any other function.
    pub(super) fn method_value_call(
        &mut self,
        fp: &Place,
        fty: TyId,
        (argv, argc): (vir::Local, vir::Local),
        out: &Place,
    ) {
        let mark = matches!(self.cx.kind(fty), TyKind::FnPtr { params, ret, rest: false, .. }
            if params.is_empty() && matches!(self.cx.kind(ret), TyKind::Unit));
        if !mark || !self.cx.has_proxies() {
            return;
        }
        let env = Operand::Copy(proj(fp, Proj::Field(1)));
        let want = self.unbound_env();
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, env, want));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        self.any_drop_args(argv, 0, argc);
        let text = self.str_lit(METHOD_VALUE_CALL);
        let str_ty = self.cx.intern(TyKind::Str);
        self.any_box_into(text, str_ty, out);
        self.ret_status(ST_CLASS_CALL);
        self.switch_to(no);
    }

    /// The env of every method read as a value (module docs), which is how
    /// `Intrinsic::AnyUnboundMethod` tells one from a function value: static data whose drop and
    /// clone entries are null, so a closure holding it neither counts nor copies it. A static of
    /// its own, not `static_bytes`' (its address is the mark), memoized under a key no content
    /// has (alignment 0).
    fn unbound_env(&mut self) -> Operand {
        let mut bytes = vec![0u8; 16];
        bytes.extend_from_slice(b"unbound\0");
        let key = (bytes, 0);
        let id = match self.cx.static_map.get(&key) {
            Some(&id) => id,
            None => {
                let id = StaticId(self.cx.statics.len() as u32);
                self.cx.statics.push(StaticData {
                    bytes: key.0.clone(),
                    align: 8,
                    ..Default::default()
                });
                self.cx.static_map.insert(key, id);
                id
            }
        };
        Operand::Const(Const::Static(id), Ty::Ptr)
    }

    /// `AnyUnboundMethod(a)`.
    pub(super) fn any_unbound_method(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let (data, desc) = self.any_parts(v, t);
        let out = Place::local(self.temp(Ty::Bool));
        self.assign(
            out.clone(),
            Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
        );
        let tag = self.any_tag_of(desc);
        let fun = cint(super::any::TAG_FUNCTION as i128, Ty::U64);
        let is_fn = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, fun));
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(is_fn, yes, done);
        self.switch_to(yes);
        let ca = self.cx.closure_agg();
        let p = self.operand_place(data, Ty::Ptr);
        let env = Operand::Copy(proj(&proj(&p, Proj::Deref(Ty::Agg(ca))), Proj::Field(1)));
        let want = self.unbound_env();
        self.assign(out.clone(), Rvalue::Binary(BinOp::Eq, env, want));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// In `lower_args`, once the receiver `recv` of a direct call of the method `def<targs>`
    /// on a proxiable class is lowered (`proxy_recv`): the `get` trap's read of the method.
    pub(super) fn proxy_recv_lowered(&mut self, (def, targs): (DefId, Vec<TyId>), recv: &Operand) {
        if self.member_getter(def) {
            return;
        }
        if !self.method_readable(def, &targs) {
            return self.proxy_method_check(recv, (&self.method_name(def), false));
        }
        let name = self.method_name(def);
        self.proxy_method_get(recv, &name, &[(def, targs)], None);
    }

    /// A virtual call at `slot` on the class `cls` whose receiver is `recv` and whose entry
    /// is `entry`: the `get` trap's read of the method when `recv` is a proxy.
    pub(super) fn proxy_virtual_get(
        &mut self,
        recv: &Operand,
        cls: TyId,
        slot: u32,
        entry: &Operand,
    ) {
        let TyKind::Adt(d, _) = self.cx.kind(cls) else {
            return;
        };
        let m = self.cx.adt_def(d).vtable[slot as usize];
        let targs = self.cx.method_targs(m, cls);
        if self.member_getter(m) {
            return;
        }
        if !self.method_readable(m, &targs) {
            return self.proxy_method_check(recv, (&self.method_name(m), false));
        }
        let name = self.method_name(m);
        let cands = self.cx.proxy_slot_cands(cls, slot);
        self.proxy_method_get(recv, &name, &cands, Some(entry));
    }

    /// Before the text of the object `obj` of class `ty` from its `toString()` or `valueOf()`, `def`:
    /// the `get` trap's read of the method when `obj` is a proxy (of a proxy typed as a base class,
    /// whose own type has no such method, #6073).
    pub(super) fn proxy_text_get(&mut self, obj: vir::Local, def: DefId, ty: TyId) {
        if !self.cx.proxiable(ty) || self.cx.fn_def(def).self_ty.is_none() {
            return;
        }
        let recv = Operand::Copy(Place::local(obj));
        let targs = self.cx.method_targs(def, ty);
        if !self.method_readable(def, &targs) {
            return self.proxy_method_check(&recv, (&self.method_name(def), false));
        }
        let name = self.method_name(def);
        self.proxy_method_get(&recv, &name, &[(def, targs)], None);
    }

    /// Can the method `def<targs>` be read as a value (so a `get` trap's answer can be checked
    /// against it)? Not an async method or one that owns its receiver: a call of one through
    /// a proxy with a `get` trap is a `TypeError` naming #823 (`proxy_method_check`).
    fn method_readable(&mut self, def: DefId, targs: &[TyId]) -> bool {
        let f = self.cx.fn_def(def);
        let owned = f
            .params
            .first()
            .is_some_and(|p| p.mode == hir::PassMode::Owned);
        !f.is_async && !owned && self.cx.method_value_ty(def, targs).is_some()
    }

    /// Is `args[0]` of a call of the method `def` a receiver of a proxiable class?
    pub(super) fn proxiable_receiver(&mut self, def: DefId, args: &[hir::Expr]) -> bool {
        if self.cx.fn_def(def).self_ty.is_none() || args.is_empty() {
            return false;
        }
        let rty = self.sub(args[0].ty);
        self.cx.is_class(rty) && self.cx.proxiable(rty)
    }

    /// Is `def` a getter sema made that reads a member through `any` (`C.<any name>`: a part
    /// interface's slot on a class instance brand, velt_sema intersection_class_parts.rs)? No
    /// `get` trap answers it as a method: its read runs the trap for the member's own name.
    fn member_getter(&self, def: DefId) -> bool {
        self.cx.fn_def(def).name.contains(".<any ")
    }

    /// The property name of the method `def` (its name after the class's).
    fn method_name(&self, def: DefId) -> String {
        let name = &self.cx.fn_def(def).name;
        let name = name.rsplit('.').next().unwrap_or(name);
        slot_member(name).0.to_string()
    }

    /// The property name of the method at `slot` of the class `cls`.
    pub(super) fn slot_method_name(&self, cls: TyId, slot: u32) -> String {
        let TyKind::Adt(d, _) = self.cx.kind(cls) else {
            super::ice("a virtual call on a non-class")
        };
        self.method_name(self.cx.adt_def(d).vtable[slot as usize])
    }

    /// Before a call of the method `name` on the receiver `recv` of a proxiable class (module
    /// docs): a proxy whose handler has a `get` trap reads the method through it, and the
    /// answer must be one of `cands` read as a value (with `entry`, the one whose `this` entry
    /// it is).
    fn proxy_method_get(
        &mut self,
        recv: &Operand,
        name: &str,
        cands: &[(DefId, Vec<TyId>)],
        entry: Option<&Operand>,
    ) {
        if self.dead() {
            return;
        }
        let recv = self.rvalue_temp(Ty::Ptr, Rvalue::Use(recv.clone()));
        let entry = entry.map(|e| self.rvalue_temp(Ty::Ptr, Rvalue::Use(e.clone())));
        self.proxy_split(
            &recv,
            |lw, u| lw.proxy_method_cold(u, name, cands, entry.as_ref()),
            |_| {},
        );
    }

    fn proxy_method_cold(
        &mut self,
        u: Operand,
        name: &str,
        cands: &[(DefId, Vec<TyId>)],
        entry: Option<&Operand>,
    ) {
        self.view_call_error(&u, name, false);
        let pty = self.cx.proxy_class_ty();
        let TyKind::Adt(pd, _) = self.cx.kind(pty) else {
            super::ice("the `Proxy` class")
        };
        let m = self.dyn_members_of(pd).into_iter().find(|m| {
            m.name == velt_common::std_key!(proxy_has_get) && m.kind == hir::DynMemberKind::Method
        });
        let Some(m) = m else {
            super::ice("the `Proxy` class without `[PROXY_HAS_GET]`")
        };
        let fid = self.cx.func_for(m.def, vec![]);
        let b = self.cx.intern(TyKind::Bool);
        let has = self.finish_call(Callee::Func(fid), vec![u.clone()], b, None);
        let (trap, done) = (self.new_block(), self.new_block());
        self.branch(has, trap, done);
        self.switch_to(trap);
        self.push_scope(ScopeKind::Block);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let data = self.copy_to_temp(u, Ty::Ptr);
        let ka = self.proxy_key_addr(name);
        let kl = self.copy_to_temp(ka, Ty::Ptr);
        let k = self.proxy_key(ProxyKey::Str(kl));
        let r = self.proxy_receiver(data, pty);
        let res = Place::local(self.temp(avt));
        if !self.proxy_invoke(
            velt_common::std_key!(proxy_get),
            data,
            pty,
            vec![(k, any), (r, any)],
            &res,
        ) {
            super::ice("the `Proxy` class without `[PROXY_GET]`");
        }
        let fd = self.copy_to_temp(Operand::Copy(proj(&res, Proj::Field(0))), Ty::Ptr);
        let fdesc = Operand::Copy(proj(&res, Proj::Field(1)));
        let ok = Place::local(self.temp(Ty::Bool));
        self.assign(
            ok.clone(),
            Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
        );
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        for (def, targs) in cands {
            let Some(fty) = self.cx.method_value_ty(*def, targs) else {
                continue;
            };
            let next = self.new_block();
            let want = self.vtable_addr(VtableKey::Impl(imp, fty));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, fdesc.clone(), want));
            let yes = self.new_block();
            self.branch(is, yes, next);
            self.switch_to(yes);
            let vp = self.any_value_place(fd, fty);
            let code = Operand::Copy(proj(&vp, Proj::Field(0)));
            let thunk = self
                .cx
                .func(Work::Thunk(ThunkKind::Unbound, *def, targs.clone()));
            let mut same =
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, code, cfunc(thunk)));
            if let Some(e) = entry {
                let own = self.cx.self_entry(*def, targs.clone());
                let at =
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, e.clone(), cfunc(own)));
                same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, same, at));
            }
            let hit = self.new_block();
            self.branch(same, hit, next);
            self.switch_to(hit);
            self.assign(
                ok.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool)),
            );
            self.goto(next);
            self.switch_to(next);
        }
        self.drop_glue(res, any);
        let (good, bad) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(ok), good, bad);
        self.switch_to(bad);
        self.panic_msg(&format!(
            "TypeError: the `get` trap of this proxy answered '{name}' with something other than the method itself, which is not supported yet (#823)"
        ));
        self.terminate(Terminator::Unreachable);
        self.switch_to(good);
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
    }

    /// An object converted to the object type `ty` by copying its fields (`AdtLit` with
    /// `converted`): when the source is of a proxiable type and holds a typed proxy, the result
    /// is that proxy (decision 2 of #823: a proxy passed where another object type is expected
    /// keeps its identity, and its traps still run); otherwise the copy. `strict`
    /// (`Conversion::ProxyOnly`): a copy the program could tell from the original, which a
    /// plain source refuses with a `TypeError` instead.
    pub(super) fn converted_lit(
        &mut self,
        ty: TyId,
        (fields, at): (&[hir::Expr], super::adt::LitAt),
        strict: bool,
    ) -> Operand {
        let Some(base) = fields.iter().find_map(copied_source) else {
            return self.adt_lit(ty, fields, at);
        };
        let (from, to) = (self.sub(base.ty), self.sub(ty));
        self.cx.note_proxy_cast(from, to);
        if self.dead() {
            return self.adt_lit(ty, fields, at);
        }
        if !(self.cx.proxiable(from) && self.cx.proxiable(to)) {
            if !strict {
                return self.adt_lit(ty, fields, at);
            }
            self.refuse_copy();
            return self.zero_value(Ty::Ptr);
        }
        let v = self.expr(base);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        let out = Place::local(self.temp(Ty::Ptr));
        let tagged = self.proxy_tagged(p.clone());
        let (cold, hot, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(tagged, cold, hot);
        self.switch_to(cold);
        let s = self.share_value(p, to);
        self.assign(out.clone(), Rvalue::Use(s));
        self.goto(join);
        self.switch_to(hot);
        if strict {
            self.refuse_copy();
        } else {
            self.push_scope(ScopeKind::Block);
            // The copy is registered as a temporary, as `adt_lit` leaves it: moved into `out`,
            // which is registered instead once both paths meet.
            let c = self.adt_lit(ty, fields, at);
            if let Operand::Copy(p) = &c {
                self.take_temp(&p.clone());
            }
            self.assign(out.clone(), Rvalue::Use(c));
            self.pop_scope();
            if !self.dead() {
                self.goto(join);
            }
        }
        self.switch_to(join);
        self.own_place(out.clone(), to);
        Operand::Copy(out)
    }

    /// A conversion that would copy a plain object where the program could tell the
    /// copy from the original (`Conversion::ProxyOnly`): a `TypeError`.
    fn refuse_copy(&mut self) {
        self.panic_msg("TypeError: converting this object to another object type would copy it, and this program could tell the copy from the original; only a proxy keeps its identity through this conversion yet (#823)");
        self.terminate(Terminator::Unreachable);
    }
}

/// The source place a field of a converted object literal reads (`src.f`, or a share of it).
fn copied_source(f: &hir::Expr) -> Option<&hir::Expr> {
    use hir::ExprKind as K;
    match &f.kind {
        K::Field { base, .. } => Some(base),
        K::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } => args.first().and_then(copied_source),
        _ => None,
    }
}

/// The member the interface slot (or the class's method for one) named `name` reads, and whether
/// it sets it: `<dyn go>` is the entry for `go`, `<n>` the getter of a field, `<set n>` its setter.
pub(super) fn slot_member(name: &str) -> (&str, bool) {
    let inside = |p: &str| name.strip_prefix(p).and_then(|n| n.strip_suffix('>'));
    match (inside("<dyn "), inside("<set "), inside("<")) {
        (Some(n), ..) => (n, false),
        (_, Some(n), _) => (n.strip_suffix("()").unwrap_or(n), true),
        (.., n) => (n.unwrap_or(name), false),
    }
}
