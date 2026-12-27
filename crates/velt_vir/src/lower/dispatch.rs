//! Dynamic dispatch (callee.rs has the common call path):
//! - `Callee::Virtual`: object vtable dispatcher → method entry → `entry(obj, args…)`;
//! - `Callee::Dyn`: interface value `{ data, vtable }` → `entry(data, args…)`.
//!
//! Entries use the borrow ABI, so the receiver is borrowed; a spawned call transfers it
//! (transfer.rs).

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::operand::proj;
use super::spawn_args::SpawnedOn;
use super::{ice, FnLower};
use crate::vir::{Operand, Proj, Rvalue, Ty};

impl super::Cx<'_> {
    /// Param modes (`this` first) of interface method `slot`: the join over the default and
    /// every implementation (`BorrowMut` if any of them modifies the param); `None` when
    /// nothing implements the interface.
    pub(in crate::lower) fn dyn_modes(&mut self, iface: DefId, slot: u32) -> Option<Vec<PassMode>> {
        super::record::answer("dyn_modes", (iface, slot), |_| {
            self.find_dyn_modes(iface, slot)
        })
    }

    fn find_dyn_modes(&mut self, iface: DefId, slot: u32) -> Option<Vec<PassMode>> {
        if let Some(modes) = self.dyn_modes_memo.get(&(iface, slot)) {
            return modes.clone();
        }
        let modes = self.join_impl_modes(iface, slot);
        self.dyn_modes_memo.insert((iface, slot), modes.clone());
        modes
    }

    /// [`Self::dyn_modes`] computed (once per slot: every dyn call of a widely implemented
    /// interface would otherwise visit all its impls).
    fn join_impl_modes(&mut self, iface: DefId, slot: u32) -> Option<Vec<PassMode>> {
        let hir::Def::Interface(idef) = self.hir.def(iface) else {
            ice("interface call on a non-interface")
        };
        let impls = self.impls_of(iface);
        let hir = self.hir;
        let methods = idef.methods[slot as usize]
            .default
            .into_iter()
            .chain(impls.iter().map(|&i| hir.imp(i).methods[slot as usize]));
        let mut join: Option<Vec<PassMode>> = None;
        for m in methods {
            // An implementation of a std module the program doesn't load, which a build by
            // units lists without its methods (`hir::Def::Absent`): no value has its type.
            if matches!(self.hir.def(m), hir::Def::Absent) {
                continue;
            }
            let f = self.fn_def(m);
            let modes = match f.self_ty {
                Some(_) => method_modes(f),
                // A generic closure (glue/generic_slots.rs): the receiver is the boxed closure,
                // then its declared params.
                None => std::iter::once(PassMode::Borrow)
                    .chain(f.params[f.captures.len()..].iter().map(|p| p.mode))
                    .collect(),
            };
            match &mut join {
                None => join = Some(modes),
                Some(j) => {
                    for (a, b) in j.iter_mut().zip(modes) {
                        if b == PassMode::BorrowMut {
                            *a = b;
                        }
                    }
                }
            }
        }
        join
    }

    /// Error type of a call through interface method `slot` of `iface<args>`: sema's
    /// `InterfaceMethodDef::throws` (in the interface's type params) with the `Dyn`'s args, or the
    /// one error type of all. A promise's slot has one only then: what an implementation that isn't
    /// async throws before it has a promise leaves the call.
    pub(super) fn slot_throws(&mut self, iface: DefId, slot: u32, args: &[TyId]) -> Option<TyId> {
        let hir::Def::Interface(idef) = self.hir.def(iface) else {
            ice("interface call on a non-interface")
        };
        let m = &idef.methods[slot as usize];
        let t = match self.hir.types().one_error {
            Some(e) => e,
            None => self.subst(m.throws?, args),
        };
        let t = self.error_ty(Some(t))?;
        self.slot_can_throw(iface, slot).then_some(t)
    }
}

impl FnLower<'_, '_> {
    /// The receiver of a vtable call. Entries borrow it (an owning target, such as an async
    /// method, takes its own reference in its thunk), so a receiver that sema moved into the
    /// call (its last use, when the method owns `this`) is a temporary dropped after the call.
    pub(super) fn receiver(&mut self, recv: &hir::Expr) -> Operand {
        if super::moved_args::is_moved(recv) {
            let v = self.consume(recv);
            let ty = self.sub(recv.ty);
            self.own_value(v, ty)
        } else {
            self.expr(recv)
        }
    }

    /// The receiver `rv` of a call that starts a spawned task (`transfer`): the task gets a deep
    /// copy (through the vtable's clone glue when the static type is a base class or an
    /// interface), which the caller releases before the task starts, with the arguments
    /// (spawn_args.rs).
    fn spawned_on(&mut self, rv: &Operand, ty: TyId, transfer: bool) -> Option<SpawnedOn> {
        transfer.then(|| SpawnedOn::new(rv.clone(), ty))
    }

    /// The receiver `rv` of a dispatched call (`args[0]`), held against the arguments after it.
    /// An argument may replace or free what the receiver was read from (`xs[0].m(clear())`
    /// where `clear` pops `xs`, `x.f = v()` where `v` reassigns `x`), and JavaScript calls the
    /// method on the object read before, so the receiver gets a reference of its own for the
    /// call, as a class method's receiver does (`lower_args`). Arguments that run no code that
    /// can change memory or write a local leave the receiver as it was read.
    pub(super) fn hold_receiver(&mut self, rv: Operand, args: &[hir::Expr]) -> Operand {
        // A frozen receiver changes for nobody, and is not counted (frozen.rs).
        if self.ask.passes || self.frozen_root(&args[0]) {
            return rv;
        }
        let later = self.later_each(args).first().copied().unwrap_or_default();
        self.hold(rv, args[0].ty, later)
    }

    /// A call through a vtable: its code takes no frozen arguments as they are (frozen.rs
    /// `unfrozen_args`).
    pub(super) fn call_virtual(
        &mut self,
        slot: u32,
        args: &[hir::Expr],
        ty: TyId,
        transfer: bool,
    ) -> Operand {
        self.unfrozen_args(|lw| lw.call_virtual_in(slot, args, ty, transfer))
    }

    fn call_virtual_in(
        &mut self,
        slot: u32,
        args: &[hir::Expr],
        ty: TyId,
        transfer: bool,
    ) -> Operand {
        let recv = args
            .first()
            .unwrap_or_else(|| ice("virtual call without receiver"));
        let cls = self.sub(recv.ty);
        let TyKind::Adt(d, _) = self.cx.kind(cls) else {
            ice("virtual call on a non-class receiver")
        };
        let method = self.cx.adt_def(d).vtable[slot as usize];
        let modes = method_modes(self.cx.fn_def(method));
        // It may be a base class's, which has type arguments of its own.
        let targs = self.cx.method_targs(method, cls);
        let throws = self.cx.class_slot_throws((d, slot), (method, &targs));
        // The method or an argument may replace or free the receiver where it was read from
        // (`XS[0].m(clear())` where `clear` empties a module array, `this.items[0].m(reset())`),
        // so it is stabilized as a class method's receiver is (`lower_args`): a receiver read
        // through a counted object, a cell or module state is shared for the call, then held
        // against the arguments.
        let rv = self.given_on((transfer, cls), |lw| {
            let passed = lw.passed_on(recv);
            let rv = match !super::moved_args::is_moved(recv) {
                _ if passed.is_some() => passed.unwrap_or_else(super::unit),
                true => {
                    let reach = lw.dispatched_recv_reach(args);
                    lw.stable_borrow_in(recv, &args[1..], true, reach)
                }
                false => lw.receiver(recv),
            };
            lw.hold_receiver(rv, args)
        });
        let on = self.spawned_on(&rv, cls, transfer);
        let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(rv));
        if self.cx.proxiable(cls) && !transfer && !self.slots_call(method) {
            if let Some(name) = self.accessor_name(method, args.len()) {
                let ret = self.sub(ty);
                let at = (obj.clone(), cls, slot);
                return match args.get(1) {
                    // (A vtable's code borrows what it is given.)
                    Some(v) => {
                        let value = (&*name, v, PassMode::Borrow);
                        self.proxy_setter_write(&obj, value, |lw, value| {
                            lw.accessor_entry_call(at, value, (ret, throws))
                        })
                    }
                    None => self.proxy_getter_read(&obj, (&name, ret), |lw| {
                        lw.accessor_entry_call(at, vec![], (ret, throws))
                    }),
                };
            }
        }
        let entry = match self.cx.proxiable(cls) {
            true => {
                let member = self.slot_method_name(cls, slot);
                let vt = self.proxy_obj_vtable(obj.clone(), cls, &member);
                let entry = self.dispatch(vt, slot as i128);
                self.proxy_virtual_get(&obj, cls, slot, &entry);
                entry
            }
            false => {
                let vt = self.obj_vtable(obj.clone(), cls);
                self.dispatch(vt, slot as i128)
            }
        };
        let ret = self.sub(ty);
        self.cx.reach.by(super::can_throw::By::Method((d, slot), method, targs));
        let r = self.call_ptr(entry, obj, &args[1..], Some(&modes), (ret, throws, on));
        self.cx.reach.done();
        r
    }

    /// The slot of method `slot` of interface `iface` in the table of the interface value type
    /// `recv` (an interface that is `iface` or extends it), found by name; `None` when `recv` is
    /// not an interface value.
    pub(super) fn dyn_slot_for(&mut self, iface: DefId, slot: u32, recv: TyId) -> Option<u32> {
        let TyKind::Dyn(have, _) = self.cx.kind(recv) else {
            return None;
        };
        if have == iface {
            return Some(slot);
        }
        let (hir::Def::Interface(want), hir::Def::Interface(own)) =
            (self.cx.hir.def(iface), self.cx.hir.def(have))
        else {
            return None;
        };
        let name = &want.methods.get(slot as usize)?.name;
        if let Some(found) = own.methods.iter().position(|m| &m.name == name) {
            return Some(found as u32);
        }
        // A field's getter (`<v>`) or setter (`<set v>`) slot of the bound, filled by a getter
        // or setter of a literal's own interface (`T extends { v: number }`).
        let inner = name.strip_prefix('<')?.strip_suffix('>')?;
        let found = own.methods.iter().position(|m| m.name == inner)?;
        Some(found as u32)
    }

    /// The field whose setter slot `slot` of bound `iface` is, when the interface value `recv`
    /// instantiating the bound has only a getter for it (a literal `{ get v() { … } }` passed
    /// for `T extends { v: number }` and written through `T`).
    pub(super) fn dyn_getter_only(
        &mut self,
        iface: DefId,
        slot: u32,
        recv: TyId,
    ) -> Option<String> {
        let TyKind::Dyn(have, _) = self.cx.kind(recv) else {
            return None;
        };
        let hir::Def::Interface(want) = self.cx.hir.def(iface) else {
            return None;
        };
        let name = want.methods.get(slot as usize)?.name.clone();
        let field = name.strip_prefix("<set ")?.strip_suffix('>')?.to_string();
        let hir::Def::Interface(own) = self.cx.hir.def(have) else {
            return None;
        };
        own.methods.iter().any(|m| m.name == field).then_some(field)
    }

    /// A call through an interface value's table: its code takes no frozen arguments as they
    /// are (frozen.rs `unfrozen_args`).
    pub(super) fn call_dyn(
        &mut self,
        slot: u32,
        method_type_args: &[TyId],
        args: &[hir::Expr],
        ty: TyId,
        transfer: bool,
    ) -> Operand {
        self.unfrozen_args(|lw| lw.call_dyn_in(slot, method_type_args, args, ty, transfer))
    }

    fn call_dyn_in(
        &mut self,
        slot: u32,
        method_type_args: &[TyId],
        args: &[hir::Expr],
        ty: TyId,
        transfer: bool,
    ) -> Operand {
        let recv = args
            .first()
            .unwrap_or_else(|| ice("interface call without receiver"));
        let dty = self.sub(recv.ty);
        let margs: Vec<TyId> = method_type_args.iter().map(|&t| self.sub(t)).collect();
        let (modes, throws, generic) = match self.cx.kind(dty) {
            TyKind::Dyn(iface, iargs) => (
                self.cx.dyn_modes(iface, slot),
                self.cx.slot_throws(iface, slot, &iargs),
                // A generic function type's `#call` always has an instantiation table (a
                // generic closure's, `closure_entries`), also with no type arguments of its own
                // (a rest parameter its arguments decide, `velt_sema` `resolve::decided_rest`).
                (!margs.is_empty() || self.cx.is_generic_fn_value(dty))
                    .then_some((iface, iargs, slot)),
            ),
            _ => ice("interface call on a non-interface receiver"),
        };
        // A receiver read from a place the method may replace gets a reference of its own for
        // the call (receiver.rs): the method is only known at run time. So does one read beside
        // an argument that may hold its container, which the method may write through
        // (`a.y.len(a)`, `dispatched_recv_reach`).
        let rv = self.given_on((transfer, dty), |lw| {
            let beside =
                !super::moved_args::is_moved(recv) && lw.dispatched_recv_reach(args).sibling;
            let passed = lw.passed_on(recv);
            let rv = match beside || lw.replaceable_receiver(recv) {
                _ if passed.is_some() => passed.unwrap_or_else(super::unit),
                true => lw.held_receiver(recv),
                false => lw.receiver(recv),
            };
            lw.hold_receiver(rv, args)
        });
        let on = self.spawned_on(&rv, dty, transfer);
        let rp = self.place_of(rv, dty);
        let data = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&rp, Proj::Field(0)))),
        );
        let vt = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&rp, Proj::Field(1)))),
        );
        if self.cx.has_proxies() {
            // The interface value may hold a typed proxy (its data tagged): the same check as
            // a direct call through the proxy.
            let member = self.dyn_member(dty, slot);
            self.proxy_method_check(&data, (&member.0, member.1));
        }
        let entry = match generic {
            Some(key) => self.dispatch_generic(vt, key, margs),
            None => self.dispatch(vt, slot as i128),
        };
        let ret = self.sub(ty);
        if let TyKind::Dyn(iface, _) = self.cx.kind(dty) {
            self.cx.reach.by(super::can_throw::By::Slot(iface, slot));
        }
        let r = self.call_ptr(entry, data, &args[1..], modes.as_deref(), (ret, throws, on));
        self.cx.reach.done();
        r
    }

    /// The member the slot `slot` of the interface type `t` reads, and whether it sets it.
    fn dyn_member(&self, t: TyId, slot: u32) -> (String, bool) {
        let TyKind::Dyn(iface, _) = self.cx.kind(t) else {
            ice("interface call on a non-interface receiver")
        };
        let hir::Def::Interface(i) = self.cx.hir.def(iface) else {
            ice("interface call on a non-interface")
        };
        let (name, sets) = super::proxy_method::slot_member(&i.methods[slot as usize].name);
        (name.to_string(), sets)
    }
}

/// Param modes of a method, `this` first.
fn method_modes(f: &hir::FnDef) -> Vec<PassMode> {
    f.params.iter().map(|p| p.mode).collect()
}
