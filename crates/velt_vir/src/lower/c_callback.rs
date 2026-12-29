//! `NativeCallback<F>` (#2187 step 5, docs/internals/design/c-ffi.md "Native callbacks"): the C
//! function C calls with a callback's user data (a trampoline), and the entry its queued calls run
//! through (a drain), built for the closure's type `C` and the position `k` of `F`'s
//! `CallbackContext` parameter (sema `body/expr/native_callback.rs`). `F` is `C`'s parameters with
//! a pointer inserted at `k`, and `C`'s result.
//!
//! The trampoline (`Work::CTrampoline`, `F`'s C signature, `stops_unwind`) passes the context, a
//! key, to std's `callbackEnter` (std/ffi/callback_slots.velt), which answers with the callback's
//! slot, to run its closure now (then `callbackLeave`); with a queued call's entry + 1, whose
//! argument words it fills before `callbackPublish`; or with 0, a dropped call. A call to queue
//! with `CStr` arguments is answered 1: the trampoline sizes its strings, reserves its entry and
//! their bytes with `callbackQueue`, copies them there (`callbackBytes`) and points its words at
//! the copies. The closure is the function value at slot + 16 (code, environment), called as any
//! function value is. An error it
//! throws is reported as uncaught and ends the process, as for a `CFunction` (c_thunk.rs).
//!
//! The drain entry (`Work::CDrain`, `(slot, entry, _)`) is what std's drain task calls, with the
//! slot's lock held, for each queued call: the closure with the entry's words.

use velt_sema::hir::{CTy, TyId, TyKind};

use super::c_call;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, ice, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Where a queued call's argument words start in its entry (std/ffi/callback_ring.velt).
const ARGS: i128 = 32;

impl Cx<'_> {
    /// Does a closure take a `string` (for a `CStr`) or `string | null` (for a `CStr | null`) as
    /// type `t`?
    pub(super) fn is_str_or_null(&self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Option(inner, _) => matches!(self.kind(inner), TyKind::Str),
            k => matches!(k, TyKind::Str),
        }
    }

    /// The closure type `c`'s parameters, result and what it throws.
    fn closure_sig(&mut self, c: TyId) -> (Vec<TyId>, TyId, Option<TyId>) {
        match self.kind(c) {
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => {
                let throws = self.error_ty(Some(throws));
                (params, ret, throws)
            }
            _ => ice("a NativeCallback's closure is not a function value"),
        }
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// `NativeCallbackTrampoline(closure, k)` or `NativeCallbackDrain(closure, k)` (`drain`): the
    /// address of the function built for the closure's type and `k`, as a `usize`.
    pub(super) fn native_callback_entry(
        &mut self,
        closure: &velt_sema::hir::Expr,
        k: &velt_sema::hir::Expr,
        drain: bool,
    ) -> Operand {
        let velt_sema::hir::ExprKind::Lit(velt_sema::hir::Lit::Int(k)) = k.kind else {
            ice("a NativeCallback entry without its context's position")
        };
        let c = self.sub(closure.ty);
        // Its drain runs as a task: `main` runs on the executor, whose end runs what was posted.
        if drain {
            self.cx.sched_does(super::sched::TASKS);
        }
        let work = match drain {
            false => Work::CTrampoline(c, k as u32),
            true => Work::CDrain(c, k as u32),
        };
        let f = self.cx.func(work);
        let a = Operand::Const(crate::vir::Const::Func(f), Ty::Ptr);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(a, Ty::U64))
    }

    /// The C function C calls for closures of type `c` whose `F` has its context at `k`.
    pub(super) fn build_c_trampoline(cx: &'c mut Cx<'h>, c: TyId, k: u32) -> Function {
        let (cparams, ret, throws) = cx.closure_sig(c);
        let mut lw = FnLower::bare(cx, vec![]);
        lw.loc = None;
        let wasm = c_call::wasm32(&lw.cx.target);
        let k = k as usize;
        let ctys: Vec<CTy> = cparams.iter().map(|&t| lw.cx.c_fn_cty(t)).collect();
        let mut params: Vec<Ty> = ctys.iter().map(|&t| c_call::c_vir(t, wasm)).collect();
        params.insert(k, Ty::Ptr);
        let locals: Vec<_> = params.iter().map(|&t| lw.new_local(t, None)).collect();
        let cret = lw.cx.c_fn_cty(ret);
        let vret = c_call::c_vir(cret, wasm);
        let key = Operand::Copy(Place::local(locals[k]));
        let key = lw.rvalue_temp(Ty::U64, Rvalue::Cast(key, Ty::U64));
        // The C arguments but the context, in the closure's order.
        let args: Vec<Operand> = (0..params.len())
            .filter(|&i| i != k)
            .map(|i| Operand::Copy(Place::local(locals[i])))
            .collect();
        // The closure's `string`s (for `CStr`s, which C must not pass NULL for) and `string |
        // null`s (for `CStr | null`s).
        let strs: Vec<bool> = cparams.iter().map(|&t| lw.cx.is_str_or_null(t)).collect();
        let nonnull: Vec<bool> = cparams
            .iter()
            .map(|&t| matches!(lw.cx.kind(t), TyKind::Str))
            .collect();
        // A `void` `F`'s call may be queued, with its `CStr`s copied into the ring: then
        // `callbackEnter` answers 1 (`SIZE_FIRST`, std/ffi/callback_slots.velt), and their sizes
        // are reserved with `callbackQueue`. A call run now sizes nothing.
        let sized = vret == Ty::Unit && strs.contains(&true);
        let r = hooks::ffi_callback_enter(
            &mut lw,
            hooks::Construct::NativeCallback,
            ty::USize::arg(key.clone()),
            ty::USize::arg(cint(sized as i128, Ty::U64)),
        )
        .emit(&mut lw)
        .op();
        let none = match vret {
            Ty::Unit => unit(),
            t => cint(0, t),
        };
        lw.return_if_zero(r.clone(), none.clone());
        let (queue, now) = (lw.new_block(), lw.new_block());
        let queued = match sized {
            true => Rvalue::Binary(BinOp::Eq, r.clone(), cint(1, Ty::U64)),
            false => {
                let low = lw.rvalue_temp(
                    Ty::U64,
                    Rvalue::Binary(BinOp::BitAnd, r.clone(), cint(1, Ty::U64)),
                );
                Rvalue::Binary(BinOp::Ne, low, cint(0, Ty::U64))
            }
        };
        let queued = lw.rvalue_temp(Ty::Bool, queued);
        lw.branch(queued, queue, now);
        lw.switch_to(queue);
        let mut sizes = vec![None; args.len()];
        let e1 = match sized {
            true => {
                let mut bytes = cint(0, Ty::U64);
                for (i, a) in args.iter().enumerate().filter(|&(i, _)| strs[i]) {
                    let p = lw.rvalue_temp(Ty::U64, Rvalue::Cast(a.clone(), Ty::U64));
                    let n = hooks::ffi_c_str_size(
                        &mut lw,
                        hooks::Construct::NativeCallback,
                        ty::USize::arg(p),
                    )
                    .emit(&mut lw)
                    .op();
                    bytes = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, bytes, n.clone()));
                    sizes[i] = Some(n);
                }
                let e1 = hooks::ffi_callback_queue(
                    &mut lw,
                    hooks::Construct::NativeCallback,
                    ty::USize::arg(key.clone()),
                    ty::USize::arg(bytes),
                )
                .emit(&mut lw)
                .op();
                lw.return_if_zero(e1.clone(), none.clone());
                lw.stop_if_null_c_strs(&args, &nonnull);
                e1
            }
            false => r.clone(),
        };
        let e = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, e1, cint(1, Ty::U64)));
        // A `CStr`'s word is its copy in the call's bytes (0 for NULL), which the drain reads.
        let mut dst = match sized {
            true => Some(
                hooks::ffi_callback_bytes(
                    &mut lw,
                    hooks::Construct::NativeCallback,
                    ty::USize::arg(e.clone()),
                )
                .emit(&mut lw)
                .op(),
            ),
            false => None,
        };
        for (i, (a, &ct)) in args.iter().zip(&ctys).enumerate() {
            let t = c_call::c_vir(ct, wasm);
            let at = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Add, e.clone(), cint(ARGS + 8 * i as i128, Ty::U64)),
            );
            let (Some(n), Some(d)) = (sizes[i].clone(), dst.clone()) else {
                lw.store_c_word(at, a.clone(), t);
                continue;
            };
            let p = lw.rvalue_temp(Ty::U64, Rvalue::Cast(a.clone(), Ty::U64));
            let w = hooks::ffi_c_str_put(
                &mut lw,
                hooks::Construct::NativeCallback,
                ty::USize::arg(d.clone()),
                ty::USize::arg(p),
                ty::USize::arg(n.clone()),
            )
            .emit(&mut lw)
            .op();
            lw.store_c_word(at, w, Ty::U64);
            dst = Some(lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, d, n)));
        }
        hooks::ffi_callback_publish(
            &mut lw,
            hooks::Construct::NativeCallback,
            ty::USize::arg(key),
            ty::USize::arg(e),
        )
        .emit(&mut lw);
        lw.terminate(Terminator::Return(none));
        lw.switch_to(now);
        lw.stop_if_null_c_strs(&args, &nonnull);
        // A `CStr`: copied, lent to the closure and dropped after it (c_thunk.rs `c_str_copy`).
        let mut copies = vec![];
        let mut wide = vec![];
        for (((a, &ct), &pt), &str) in args.iter().zip(&ctys).zip(&cparams).zip(&strs) {
            if str {
                let s = lw.c_str_copy(a.clone(), hooks::Construct::NativeCallback, pt);
                wide.push(lw.lent(s, pt));
                copies.push((s, pt));
            } else {
                wide.push(lw.widened(a.clone(), ct, pt, wasm));
            }
        }
        let value = lw.call_closure_at(r.clone(), wide, &cparams, ret, throws);
        for (s, st) in copies {
            lw.drop_glue(Place::local(s), st);
        }
        hooks::ffi_callback_leave(&mut lw, hooks::Construct::NativeCallback, ty::USize::arg(r))
            .emit(&mut lw);
        lw.foreign_called_back();
        let v = match vret {
            Ty::Unit => unit(),
            _ if c_call::narrow(cret, wasm) => lw.rvalue_temp(vret, Rvalue::Cast(value, vret)),
            _ => lw.rvalue_temp(vret, Rvalue::Use(value)),
        };
        lw.terminate(Terminator::Return(v));
        let sym = format!("velt_callback${}${k}", lw.cx.type_symbol(c));
        let mut func = lw.finish(sym, params, vret);
        func.stops_unwind = true;
        func
    }

    /// The drain's entry for closures of type `c`: `(slot, entry, _)`, the closure called with the
    /// entry's words (only a `void` closure is queued).
    pub(super) fn build_c_drain(cx: &'c mut Cx<'h>, c: TyId, k: u32) -> Function {
        let (cparams, ret, throws) = cx.closure_sig(c);
        let mut lw = FnLower::bare(cx, vec![]);
        lw.loc = None;
        let wasm = c_call::wasm32(&lw.cx.target);
        let params = vec![Ty::Ptr, Ty::Ptr, Ty::Ptr];
        let locals: Vec<_> = params.iter().map(|&t| lw.new_local(t, None)).collect();
        let slot = Operand::Copy(Place::local(locals[0]));
        let slot = lw.rvalue_temp(Ty::U64, Rvalue::Cast(slot, Ty::U64));
        let e = Operand::Copy(Place::local(locals[1]));
        let e = lw.rvalue_temp(Ty::U64, Rvalue::Cast(e, Ty::U64));
        let mut args = vec![];
        let mut copies = vec![];
        for (i, &pt) in cparams.iter().enumerate() {
            let ct = lw.cx.c_fn_cty(pt);
            let t = c_call::c_vir(ct, wasm);
            let at = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Add, e.clone(), cint(ARGS + 8 * i as i128, Ty::U64)),
            );
            if lw.cx.is_str_or_null(pt) {
                // The copy of a `CStr` the trampoline made in the ring (0 for a NULL `CStr |
                // null`), copied again to a `string`, lent and dropped after (its bytes are given
                // back when the call is done).
                let p = lw.load_c_word(at, Ty::U64);
                let s = lw.c_str_copy(p, hooks::Construct::NativeCallback, pt);
                args.push(lw.lent(s, pt));
                copies.push((s, pt));
                continue;
            }
            let v = lw.load_c_word(at, t);
            args.push(lw.widened(v, ct, pt, wasm));
        }
        lw.call_closure_at(slot, args, &cparams, ret, throws);
        for (s, st) in copies {
            lw.drop_glue(Place::local(s), st);
        }
        lw.terminate(Terminator::Return(unit()));
        let sym = format!("velt_callback_drain${}${k}", lw.cx.type_symbol(c));
        let mut func = lw.finish(sym, params, Ty::Unit);
        func.stops_unwind = true;
        func
    }

    /// Returns `none` when `v` is 0 (a dropped call: nothing runs, and only a `void` `F` is
    /// queued), else goes on.
    fn return_if_zero(&mut self, v: Operand, none: Operand) {
        let zero = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, v, cint(0, Ty::U64)));
        let (dropped, given) = (self.new_block(), self.new_block());
        self.branch(zero, dropped, given);
        self.switch_to(dropped);
        self.terminate(Terminator::Return(none));
        self.switch_to(given);
    }

    /// Stops the program for a NULL `CStr` among `args` (`nonnull`), once its call runs or is
    /// queued: a dropped call reads none.
    fn stop_if_null_c_strs(&mut self, args: &[Operand], nonnull: &[bool]) {
        for (a, _) in args.iter().zip(nonnull).filter(|&(_, &s)| s) {
            self.stop_if_null(
                a.clone(),
                "C passed NULL for a `CStr` parameter of a NativeCallback",
            );
        }
    }

    /// The copy `s` of type `t` as a function value takes it: an aggregate by address.
    pub(super) fn lent(&mut self, s: vir::Local, t: TyId) -> Operand {
        match self.cx.ty(t) {
            Ty::Agg(_) => self.addr(Place::local(s)),
            _ => Operand::Copy(Place::local(s)),
        }
    }

    /// `v`, a C argument of C type `ct`, as the Velt value of type `pt` (a 32-bit `size_t` widened
    /// on wasm32).
    fn widened(&mut self, v: Operand, ct: CTy, pt: TyId, wasm: bool) -> Operand {
        match c_call::narrow(ct, wasm) {
            true => {
                let wide = self.cx.ty(pt);
                self.rvalue_temp(wide, Rvalue::Cast(v, wide))
            }
            false => v,
        }
    }

    /// Calls the function value kept at `slot` + 16 (code, environment) with `args`; its result,
    /// or for an error it throws, the report as uncaught and the end of the process.
    fn call_closure_at(
        &mut self,
        slot: Operand,
        args: Vec<Operand>,
        params: &[TyId],
        ret: TyId,
        throws: Option<TyId>,
    ) -> Operand {
        let word = |lw: &mut Self, off: i128| {
            let at = lw.rvalue_temp(
                Ty::U64,
                Rvalue::Binary(BinOp::Add, slot.clone(), cint(off, Ty::U64)),
            );
            lw.load_c_word(at, Ty::Ptr)
        };
        let code = word(self, 16);
        let env = word(self, 24);
        let mut argv = vec![env];
        argv.extend(args);
        let mut vparams = vec![Ty::Ptr];
        // An aggregate (a `CStr`'s `string`) is lent by address, as to any function value.
        vparams.extend(params.iter().map(|&t| match self.cx.ty(t) {
            Ty::Agg(_) => Ty::Ptr,
            v => v,
        }));
        let abi = self.cx.ret_abi(ret, throws);
        match (abi.out, throws) {
            (None, Some(err)) if abi.reg.is_some() => {
                let tmp = self.temp(abi.ret);
                let callee = vir::Callee::ptr(code, vparams, abi.ret);
                self.call(callee, argv, Some(Place::local(tmp)), false);
                self.ok_or_uncaught(tmp, ret, err, hooks::Construct::NativeCallback)
            }
            (Some(out), Some(err)) => {
                let tmp = self.temp(out);
                let a = self.addr(Place::local(tmp));
                argv.push(a);
                vparams.push(Ty::Ptr);
                let callee = vir::Callee::ptr(code, vparams, Ty::Unit);
                self.tag_neither(tmp, Some(err));
                self.call(callee, argv, None, false);
                self.tag_written(tmp, Some(err));
                self.ok_or_uncaught(tmp, ret, err, hooks::Construct::NativeCallback)
            }
            (None, None) => {
                let callee = vir::Callee::ptr(code, vparams, abi.ret);
                match abi.ret {
                    Ty::Unit => {
                        self.call(callee, argv, None, false);
                        unit()
                    }
                    t => {
                        let d = self.temp(t);
                        self.call(callee, argv, Some(Place::local(d)), false);
                        Operand::Copy(Place::local(d))
                    }
                }
            }
            _ => ice("a NativeCallback's closure returns through memory"),
        }
    }

    /// Writes `v` (of VIR type `t`) at address `at`.
    fn store_c_word(&mut self, at: Operand, v: Operand, t: Ty) {
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(at, Ty::Ptr));
        let Operand::Copy(p) = p else {
            ice("an address is not a temporary")
        };
        let place = Place {
            local: p.local,
            proj: vec![Proj::Deref(t)],
        };
        self.store(place, v);
    }

    /// The value of VIR type `t` at address `at`.
    fn load_c_word(&mut self, at: Operand, t: Ty) -> Operand {
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(at, Ty::Ptr));
        let Operand::Copy(p) = p else {
            ice("an address is not a temporary")
        };
        let place = proj(&Place::local(p.local), Proj::Deref(t));
        self.rvalue_temp(t, Rvalue::Use(Operand::Copy(place)))
    }
}
