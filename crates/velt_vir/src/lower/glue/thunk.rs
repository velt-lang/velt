//! Borrow-ABI entry points. Dynamic calls (function values, virtual and interface methods) pass
//! `(first: ptr, args…, [out])` with every aggregate argument borrowed by pointer. A thunk
//! adapts a function instance to that shape:
//! - `Env`: `first` is a closure env the target (a named function) does not take;
//! - `SelfData`: `first` is the receiver's data pointer; the target's `this` is that pointer
//!   (aggregates, class objects) or the value loaded from it (scalars).
//!
//! In both, a target param that takes ownership (`PassMode::Owned` of a droppable type) gets
//! another reference (a share), since the caller keeps its argument; so does an owned receiver
//! (an async method's `this`, which moves into its future). Methods need no thunk when none of
//! this applies.

use velt_sema::hir::{DefId, PassMode, TyId};

use crate::lower::{Cx, FnLower, ScopeKind, ThunkKind, Work};
use crate::vir::{self, FuncId, Function, Operand, Place, Proj, Terminator, Ty};

/// How a thunk forwards one incoming argument to its target.
enum Incoming {
    Pass,
    /// The target takes ownership: pass a share.
    Owned,
    /// The target takes the `struct` in a register (abi.rs `reg_param`).
    Reg(crate::lower::reg_args::RegParam),
}

impl Cx<'_> {
    /// Entry point for calling method `def<targs>` with the receiver's data pointer first.
    pub(in crate::lower) fn self_entry(&mut self, def: DefId, targs: Vec<TyId>) -> FuncId {
        let f = self.fn_def(def);
        let this = f.params.first().map(|p| p.ty);
        let modes: Vec<(PassMode, TyId)> = (self.passed_modes(def).into_iter())
            .zip(f.params.iter().map(|p| p.ty))
            .collect();
        let this_scalar = match this {
            Some(t) => {
                let t = self.subst(t, &targs);
                !matches!(self.ty(t), Ty::Agg(_) | Ty::Ptr)
            }
            None => true,
        };
        // `this` included: an async method owns its receiver (it moves into the future).
        let needs_copy = modes.into_iter().any(|(m, t)| {
            let t = self.subst(t, &targs);
            m == PassMode::Owned && self.tracked(t)
        });
        // An async method answers a `spawn` that asks (async_fn/ask.rs) in its thunk.
        let needs_copy = needs_copy || self.answers_asked(def);
        if this_scalar || needs_copy {
            self.func(Work::Thunk(ThunkKind::SelfData, def, targs))
        } else {
            self.func_for(def, targs)
        }
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// Another reference to a borrowed incoming argument (param local `l`), passed as owned.
    pub(in crate::lower) fn owned_copy(&mut self, l: vir::Local, vt: Ty, pty: TyId) -> Operand {
        let src = match vt {
            Ty::Agg(_) => Operand::Copy(Place {
                local: l,
                proj: [Proj::Deref(vt)].into(),
            }),
            _ => Operand::Copy(Place::local(l)),
        };
        let c = self.share_value(src, pty);
        match vt {
            Ty::Agg(_) => self.operand_addr(c, vt),
            _ => c,
        }
    }

    /// Another reference to the receiver at data pointer `first`, for a target that owns its
    /// `this` (async methods): the interface value or object keeps its own reference.
    fn owned_this(&mut self, first: vir::Local, vt: Ty, this: TyId) -> Operand {
        match vt {
            Ty::Agg(_) | Ty::Ptr => self.owned_copy(first, vt, this),
            s => {
                let v = Operand::Copy(Place {
                    local: first,
                    proj: [Proj::Deref(s)].into(),
                });
                self.share_value(v, this)
            }
        }
    }

    pub(in crate::lower) fn build_thunk(
        cx: &'c mut Cx<'h>,
        kind: ThunkKind,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        if kind == ThunkKind::Unbound {
            return cx.unbound_thunk(def, targs);
        }
        let f = cx.fn_def(def);
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let first = lw.new_local(Ty::Ptr, Some("first".into()));
        let mut params = vec![Ty::Ptr];
        let mut args = vec![];
        let skip = match kind {
            ThunkKind::Env(_) => 0,
            ThunkKind::Closure(_) => {
                args.push(Operand::Copy(Place::local(first)));
                f.captures.len()
            }
            ThunkKind::SelfData | ThunkKind::SelfThrows(_) | ThunkKind::Unbound => 1,
            // The closure's code takes its env (when it captures anything), then the declared
            // params.
            ThunkKind::BoxedClosure(_) => {
                if !f.captures.is_empty() {
                    let agg = lw.cx.closure_agg();
                    args.push(Operand::Copy(Place {
                        local: first,
                        proj: [Proj::Deref(Ty::Agg(agg)), Proj::Field(1)].into(),
                    }));
                }
                f.captures.len()
            }
        };
        let passed = lw.cx.passed_modes(def);
        // An owned receiver is copied once the params are declared (they come first).
        let mut owned_this = None;
        if matches!(kind, ThunkKind::SelfData | ThunkKind::SelfThrows(_)) {
            let this = f
                .params
                .first()
                .map(|p| p.ty)
                .unwrap_or_else(|| crate::lower::ice("method without this"));
            let tt = lw.sub(this);
            let owned = passed[0] == PassMode::Owned && lw.cx.tracked(tt);
            let reg = match by_ref_this(lw.cx, def, targs) {
                true => None,
                false => lw.cx.reg_param(def, tt, f.params[0].mode),
            };
            match lw.cx.ty(tt) {
                Ty::Unit => {}
                vt if owned => owned_this = Some((vt, tt)),
                Ty::Agg(_) if reg.is_some() => {
                    // A `struct` receiver passed in a register (abi.rs `reg_param`).
                    let reg = reg.unwrap_or_else(|| crate::lower::ice("reg"));
                    let v = Operand::Copy(Place {
                        local: first,
                        proj: [Proj::Deref(lw.cx.ty(tt))].into(),
                    });
                    let ops = lw.reg_arg(v, &reg);
                    args.extend(ops);
                }
                Ty::Agg(_) | Ty::Ptr => args.push(Operand::Copy(Place::local(first))),
                s => args.push(Operand::Copy(Place {
                    local: first,
                    proj: [Proj::Deref(s)].into(),
                })),
            }
        }
        // Params (and the out-pointer) must be the first locals; adapt them afterwards.
        let mut incoming = vec![];
        let by_ref = lw.cx.by_ref_param(def, targs);
        for (at, p) in f.params.iter().enumerate().skip(skip) {
            // A rest parameter that is a tuple here: its elements, passed on as they come
            // (`rest_tuple_params.rs`).
            if let Some(ts) = lw.rest_tuple_of(def, f, p) {
                for et in ts {
                    let evt = lw.cx.ty(et);
                    if evt == Ty::Unit {
                        continue;
                    }
                    let pt = if matches!(evt, Ty::Agg(_)) {
                        Ty::Ptr
                    } else {
                        evt
                    };
                    let l = lw.new_local(pt, None);
                    params.push(pt);
                    incoming.push((l, evt, et, Incoming::Pass));
                }
                continue;
            }
            let pty = lw.sub(p.ty);
            let vt = lw.cx.ty(pty);
            if vt == Ty::Unit {
                continue;
            }
            let by_ptr = matches!(vt, Ty::Agg(_)) || by_ref;
            let pt = if by_ptr { Ty::Ptr } else { vt };
            let l = lw.new_local(pt, None);
            params.push(pt);
            let reg = match by_ref {
                true => None,
                false => lw.cx.reg_param(def, pty, p.mode),
            };
            let adapt = if let Some(reg) = reg {
                Incoming::Reg(reg)
            } else if passed[at] == PassMode::Owned
                && lw.cx.tracked(pty)
                // A closure with an environment takes its own references.
                && !matches!(kind, ThunkKind::Closure(_))
            {
                Incoming::Owned
            } else {
                Incoming::Pass
            };
            incoming.push((l, vt, pty, adapt));
        }
        let (ret, throws) = lw.cx.call_sig(def, targs);
        let own = match kind {
            ThunkKind::Env(Some(e))
            | ThunkKind::Closure(e)
            | ThunkKind::SelfThrows(e)
            | ThunkKind::BoxedClosure(Some(e)) => lw.cx.error_ty(Some(e)),
            _ => throws,
        };
        let abi = lw.cx.ret_abi(ret, own);
        let out = abi.out.map(|out| {
            lw.cx.note_out(out);
            params.push(Ty::Ptr);
            lw.new_local(Ty::Ptr, Some("ret.out".into()))
        });
        let target = lw.cx.func_for_direct(def, targs.to_vec(), lw.mode);
        if lw.cx.passes_asked(def) {
            lw.pass_to(crate::lower::cfunc(target));
        }
        if lw.cx.answers_asked(def) {
            (lw.ret_ty, lw.throws, lw.out_ptr) = (Some(ret), own, out);
            lw.push_scope(ScopeKind::Block);
            lw.answer_spawn();
            lw.scopes.clear();
        }
        if let Some((vt, tt)) = owned_this {
            let this = lw.owned_this(first, vt, tt);
            args.push(this);
        }
        for (l, vt, pty, adapt) in incoming {
            match adapt {
                Incoming::Owned => args.push(lw.owned_copy(l, vt, pty)),
                Incoming::Pass => args.push(Operand::Copy(Place::local(l))),
                Incoming::Reg(reg) => {
                    let v = Operand::Copy(Place {
                        local: l,
                        proj: [Proj::Deref(vt)].into(),
                    });
                    let ops = lw.reg_arg(v, &reg);
                    args.extend(ops);
                }
            }
        }
        let tag = match kind {
            ThunkKind::Env(Some(e)) => {
                format!(
                    "env_E{}",
                    lw.cx.number_of(crate::lower::program::Numbered::Type, e.0)
                )
            }
            ThunkKind::Closure(e) => {
                format!(
                    "closure_E{}",
                    lw.cx.number_of(crate::lower::program::Numbered::Type, e.0)
                )
            }
            ThunkKind::Env(None) => "env".into(),
            ThunkKind::SelfData => "self".into(),
            ThunkKind::SelfThrows(e) => {
                format!(
                    "self_E{}",
                    lw.cx.number_of(crate::lower::program::Numbered::Type, e.0)
                )
            }
            ThunkKind::BoxedClosure(None) => "boxfn".into(),
            ThunkKind::BoxedClosure(Some(e)) => {
                format!(
                    "boxfn_E{}",
                    lw.cx.number_of(crate::lower::program::Numbered::Type, e.0)
                )
            }
            ThunkKind::Unbound => crate::lower::ice("a method read as a value has code of its own"),
        };
        let sym = format!("_Gthunk_{tag}_{}", lw.cx.instance_symbol(&f.name, targs));
        let attrs = lw.cx.sized_out(params.len(), abi.out);
        let done = |lw: Self| {
            let mut thunk = lw.finish(sym, params, abi.ret);
            thunk.param_attrs = attrs;
            thunk
        };
        if own != throws {
            lw.adapt_errors(target, args, (ret, throws, own), out);
            return done(lw);
        }
        if let Some(out) = out {
            args.push(Operand::Copy(Place::local(out)));
        }
        let r = match abi.ret {
            Ty::Unit => {
                lw.call(vir::Callee::Func(target), args, None, false);
                crate::lower::unit()
            }
            t => {
                let d = lw.temp(t);
                lw.call(
                    vir::Callee::Func(target),
                    args,
                    Some(Place::local(d)),
                    false,
                );
                Operand::Copy(Place::local(d))
            }
        };
        lw.terminate(Terminator::Return(r));
        done(lw)
    }

    /// Thunk body calling `target` (which throws `inner`) and returning its result as a
    /// function throwing `own` (a wider error type): errors are converted, values wrapped `Ok`.
    fn adapt_errors(
        &mut self,
        target: FuncId,
        args: Vec<Operand>,
        (ret, inner, own): (TyId, Option<TyId>, Option<TyId>),
        out: Option<vir::Local>,
    ) {
        self.ret_ty = Some(ret);
        self.throws = own;
        self.out_ptr = out;
        self.push_scope(ScopeKind::Block);
        let v = self.finish_call(vir::Callee::Func(target), args, ret, inner);
        let v = match self.cx.is_unit(ret) {
            true => None,
            false => {
                if let Operand::Copy(p) = &v {
                    self.take_temp(p);
                }
                Some(v)
            }
        };
        self.emit_return(v);
        self.scopes.clear();
    }
}

/// Is the receiver of `def`'s instance `targs` passed by reference (`Cx::by_ref_params`)?
fn by_ref_this(cx: &Cx<'_>, def: DefId, targs: &[TyId]) -> bool {
    cx.by_ref_param(def, targs)
}
