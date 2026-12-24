//! `s.k` and `s.k = v` of a class's getter and setter `k` where `s`, of a proxiable class (proxy_typed.rs), may hold a proxy:
//! in JavaScript the read runs the `get` trap for `k`, whose answer is the property's value, as a
//! field's is. A method call on a proxy instead reads the method through the trap and needs the
//! method itself back (proxy_method.rs), which a trap can't answer for a getter. A write runs the
//! `set` trap in the same way. On an object that is no proxy the accessor runs as before.

use velt_sema::hir::{self, DefId, DynMemberKind, PassMode, TyId, TyKind};

use super::glue::Glue;
use super::{FnLower, ScopeKind, Work};
use crate::vir::{Callee, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The property the method `def` of a class is the getter of (its call has the object alone), or
    /// the setter of (the object and the value).
    pub(super) fn accessor_name(&self, def: DefId, args: usize) -> Option<String> {
        let kind = match args {
            1 => DynMemberKind::Getter,
            2 => DynMemberKind::Setter,
            _ => return None,
        };
        let own = self.cx.fn_def(def).self_ty?;
        let TyKind::Adt(d, _) = self.cx.kind(own) else {
            return None;
        };
        let members = self.dyn_members_of(d);
        let m = (members.into_iter()).find(|m| m.def == def && m.kind == kind)?;
        Some(m.name)
    }

    /// The direct call `def<targs>(args)` of the getter or setter of `name`, with a result of type
    /// `ret`, on a proxiable class.
    pub(super) fn proxy_accessor_call(
        &mut self,
        (def, targs): (DefId, Vec<TyId>),
        args: &[hir::Expr],
        (name, ret): (&str, TyId),
    ) -> Operand {
        let recv = &args[0];
        let v = match super::moved_args::is_moved(recv) {
            true => self.receiver(recv, false),
            false => {
                let reach = self.dispatched_recv_reach(args);
                self.stable_borrow_in(recv, &args[1..], true, reach)
            }
        };
        let v = self.hold_receiver(v, args, false);
        let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        // One that keeps or gives back its object (`return this`) takes it owned.
        let this = self.sub(recv.ty);
        let owned = self.cx.fn_def(def).params[0].mode == PassMode::Owned;
        let own = |lw: &mut Self| match owned {
            true => lw.share_value(obj.clone(), this),
            false => obj.clone(),
        };
        if let Some(value) = args.get(1) {
            let mode = self.cx.fn_def(def).params[1].mode;
            return self.proxy_setter_write(&obj, (name, value, mode), |lw, value| {
                let pre = std::iter::once(own(lw)).chain(value.into_iter().map(|v| v.0));
                lw.call_def(def, targs, pre.collect(), &[])
            });
        }
        self.proxy_getter_read(&obj, (name, ret), |lw| {
            let pre = vec![own(lw)];
            lw.call_def(def, targs, pre, &[])
        })
    }

    /// The write of `value` to the setter of `name` (which takes it as `mode`) of the object `obj`:
    /// a proxy's `set` trap, else what `run` calls with the value's operand.
    pub(super) fn proxy_setter_write(
        &mut self,
        obj: &Operand,
        (name, value, mode): (&str, &hir::Expr, PassMode),
        run: impl FnOnce(&mut Self, Vec<(Operand, Ty)>) -> Operand,
    ) -> Operand {
        let ty = self.sub(value.ty);
        let v = self.consume_each(std::slice::from_ref(value)).pop();
        let (Some(v), false) = (v, self.dead()) else {
            return super::unit();
        };
        let vt = self.cx.ty(ty);
        if vt == Ty::Unit {
            return run(self, vec![]);
        }
        let held = Place::local(self.copy_to_temp(v, vt));
        self.proxy_split(
            obj,
            |lw, u| {
                if lw.proxy_set_routed(&u, name, &held, ty) {
                    return;
                }
                let key = lw.proxy_key_addr(name);
                let from = lw.addr(held.clone());
                let f = lw.cx.func(Work::Glue(Glue::ProxySet, ty));
                lw.call(Callee::Func(f), vec![u, key, from], None, false);
            },
            |lw| {
                lw.push_scope(ScopeKind::Block);
                if mode != PassMode::Owned {
                    lw.own_place(held.clone(), ty);
                }
                let v = match vt {
                    Ty::Agg(_) => (lw.addr(held.clone()), Ty::Ptr),
                    t => (Operand::Copy(held.clone()), t),
                };
                run(lw, vec![v]);
                lw.pop_scope();
            },
        );
        super::unit()
    }

    /// The call of the accessor in the vtable entry `slot` of the class object `obj` of `cls` (no
    /// proxy), a setter's with the operand of its borrowed value.
    pub(super) fn accessor_entry_call(
        &mut self,
        (obj, cls, slot): (Operand, TyId, u32),
        value: Vec<(Operand, Ty)>,
        (ret, throws): (TyId, Option<TyId>),
    ) -> Operand {
        let vt = self.obj_vtable(obj.clone(), cls);
        let target = self.dispatch(vt, slot as i128);
        let (mut argv, mut params) = (vec![obj], vec![Ty::Ptr]);
        for (v, t) in value {
            argv.push(v);
            params.push(t);
        }
        let abi = self.cx.ret_abi(ret, throws);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        let callee = Callee::Ptr {
            target,
            params,
            ret: abi.ret,
        };
        self.finish_call(callee, argv, ret, throws)
    }

    /// The value of the getter of `name`, of type `ret`, of the object `obj`: a proxy's `get` trap's
    /// answer, else what `run` calls.
    pub(super) fn proxy_getter_read(
        &mut self,
        obj: &Operand,
        (name, ret): (&str, TyId),
        run: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let vt = self.cx.ty(ret);
        if self.dead() || vt == Ty::Unit {
            return run(self);
        }
        let out = self.temp(vt);
        self.zero_slot(&Place::local(out), vt);
        self.own_temp(out, ret);
        self.proxy_split(
            obj,
            |lw, u| {
                if let Some(v) = lw.proxy_get_routed(&u, name, ret) {
                    return lw.assign(Place::local(out), Rvalue::Use(v));
                }
                let key = lw.proxy_key_addr(name);
                let to = lw.addr(Place::local(out));
                let f = lw.cx.func(Work::Glue(Glue::ProxyGet, ret));
                lw.call(Callee::Func(f), vec![u, key, to], None, false);
            },
            |lw| {
                lw.push_scope(ScopeKind::Block);
                let v = run(lw);
                if !lw.dead() {
                    // A result the call only lends (`return this`) is another owner's.
                    let own = matches!(&v, Operand::Copy(p) if lw.take_temp(&p.clone()));
                    let v = match own {
                        true => v,
                        false => lw.share_value(v, ret),
                    };
                    lw.assign(Place::local(out), Rvalue::Use(v));
                }
                lw.pop_scope();
            },
        );
        Operand::Copy(Place::local(out))
    }
}
