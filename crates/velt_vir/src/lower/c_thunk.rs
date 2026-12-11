//! C function pointers (`CFunction<F>`, #2187 step 5, docs/internals/design/c-ffi.md "Function
//! pointers"): the C function the compiler builds for a Velt function converted to one
//! (`Intrinsic::CFunctionOf`), and calls through one (`Intrinsic::CFunctionCall`).
//!
//! The C function (a thunk, `Work::CThunk`) has `F`'s C signature and internal linkage; only its
//! address leaves the program. It checks what crosses as an `@export`'s C function does
//! (c_export.rs): a `Ptr<T>` parameter C passes `NULL` for stops the program, and on wasm32 a
//! `usize`/`isize` crosses as a 32-bit word. It calls the function with the arguments it takes
//! (an arrow may take fewer than C passes). An error the function throws is reported as uncaught
//! and ends the process, as a top-level `throw` does: C has no exceptions to receive it. A panic
//! ends the process too, without unwinding into C (`Function::stops_unwind`). Around the call
//! the executor in Velt holds the tasks a C library's thread starts, as for an export.

use velt_sema::hir::{self, CTy, DefId, FloatTy, Nothing, TyId, TyKind};

use super::c_call;
use super::operand::proj;
use super::{cint, ice, unit, Cx, FnLower, Work};
use crate::vir::{self, BinOp, Function, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl Cx<'_> {
    /// What crosses for a value of type `t` in a C function pointer's signature (sema checked
    /// it crosses: `c_sig::c_fn_refusal`).
    pub(super) fn c_fn_cty(&self, t: TyId) -> CTy {
        match self.kind(t) {
            TyKind::Int(i) => CTy::Int(i),
            TyKind::Float(FloatTy::F32) => CTy::F32,
            TyKind::Float(_) => CTy::F64,
            TyKind::Bool => CTy::Bool,
            TyKind::Unit | TyKind::Never => CTy::Void,
            TyKind::Ptr(_) => CTy::Ptr { nullable: false },
            TyKind::Option(_, n) if n != Nothing::Both => CTy::Ptr { nullable: true },
            _ => ice("a C function pointer's signature holds a type C can't take"),
        }
    }

    /// The parameters and result of the C function type `f` (`F` of `CFunction<F>`).
    pub(super) fn c_fn_sig(&self, f: TyId) -> (Vec<TyId>, TyId) {
        match self.kind(f) {
            TyKind::FnPtr { params, ret, .. } => (params, ret),
            _ => ice("a C function pointer of something other than a function type"),
        }
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// `CFunctionOf(fun)` of type `ty` (`Ptr` of the C function type): the address of the thunk
    /// of the function `fun` names.
    pub(super) fn c_function_of(&mut self, fun: &hir::Expr, ty: TyId) -> Operand {
        let def = match &fun.kind {
            hir::ExprKind::FnRef(d, _) | hir::ExprKind::Closure(d) => *d,
            _ => ice("`CFunctionOf` of something other than a function"),
        };
        let ty = self.sub(ty);
        let TyKind::Ptr(f) = self.cx.kind(ty).clone() else {
            ice("`CFunctionOf` is not a C function pointer")
        };
        let fid = self.cx.func(Work::CThunk(def, f));
        vir_ptr(fid)
    }

    /// `CFunctionCall(f, args…)`: the call of the C function at `f` with `args`, as a `declare c`
    /// call passes them (c_call.rs), its result as a `declare c` call's.
    pub(super) fn c_function_call(&mut self, args: &[hir::Expr], ty: TyId) -> Operand {
        let [f, args @ ..] = args else {
            ice("`CFunctionCall` without its function")
        };
        let fty = self.sub(f.ty);
        let TyKind::Ptr(sig) = self.cx.kind(fty).clone() else {
            ice("`CFunctionCall` of something other than a C function pointer")
        };
        let (params, ret) = self.cx.c_fn_sig(sig);
        let wasm = c_call::wasm32(&self.cx.target);
        let target = self.expr(f);
        let target = self.freeze(target, fty);
        let mut ops = vec![];
        let mut tys = vec![];
        for (a, &p) in args.iter().zip(&params) {
            let ct = self.cx.c_fn_cty(p);
            let v = self.expr(a);
            let v = self.freeze(v, a.ty);
            let v = match c_call::narrow(ct, wasm) {
                true => {
                    let t = c_call::c_vir(ct, wasm);
                    self.rvalue_temp(t, Rvalue::Cast(v, t))
                }
                false => v,
            };
            tys.push(c_call::c_vir(ct, wasm));
            ops.push(v);
        }
        let cret = self.cx.c_fn_cty(ret);
        let vret = c_call::c_vir(cret, wasm);
        let callee = vir::Callee::Ptr {
            target,
            params: tys,
            ret: vret,
        };
        let dest = (vret != Ty::Unit).then(|| self.temp(vret));
        self.call(callee, ops, dest.map(Place::local), false);
        let Some(d) = dest else {
            return unit();
        };
        let result = Operand::Copy(Place::local(d));
        let _ = ty;
        self.c_result("a C function pointer", cret, result)
    }

    /// The C function of `def` converted to the C function type `f` (`Work::CThunk`).
    pub(super) fn build_c_thunk(cx: &'c mut Cx<'h>, def: DefId, f: TyId) -> Function {
        let (cparams, cret_ty) = cx.c_fn_sig(f);
        let fd = cx.fn_def(def);
        let (name, ret, span) = (fd.name.clone(), fd.ret, fd.span);
        let taken = fd.params.len() - fd.captures.len();
        let throws = cx.fn_throws(fd, &[]);
        let mut lw = FnLower::bare(cx, vec![]);
        lw.loc = None;
        let wasm = c_call::wasm32(&lw.cx.target);
        let ctys: Vec<CTy> = cparams.iter().map(|&t| lw.cx.c_fn_cty(t)).collect();
        let params: Vec<Ty> = ctys.iter().map(|&t| c_call::c_vir(t, wasm)).collect();
        let locals: Vec<_> = params.iter().map(|&t| lw.new_local(t, None)).collect();
        let mut args = vec![];
        for (k, (&ct, &pt)) in ctys.iter().zip(&cparams).enumerate().take(taken) {
            let v = Operand::Copy(Place::local(locals[k]));
            if let CTy::Ptr { nullable: false } = ct {
                lw.stop_if_null(
                    v.clone(),
                    &format!(
                        "C passed NULL for parameter {} of `{}`, a `Ptr<T>`, through a C function pointer: declare it `Ptr<T> | null`",
                        k + 1,
                        short(&name)
                    ),
                );
            }
            let v = match c_call::narrow(ct, wasm) {
                true => {
                    let wide = lw.cx.ty(pt);
                    lw.rvalue_temp(wide, Rvalue::Cast(v, wide))
                }
                false => v,
            };
            args.push(v);
        }
        let cret = lw.cx.c_fn_cty(cret_ty);
        let vret = c_call::c_vir(cret, wasm);
        lw.push_scope(super::ScopeKind::Block);
        lw.sched_export_call(true);
        let fid = lw.cx.func_for_direct(def, vec![], super::LkMode::Plain);
        let abi = lw.cx.ret_abi(ret, throws);
        let value = match (abi.out, throws) {
            (Some(out), Some(err)) => {
                let tmp = lw.temp(out);
                let a = lw.addr(Place::local(tmp));
                args.push(a);
                lw.call(vir::Callee::Func(fid), args, None, false);
                lw.ok_or_uncaught(tmp, ret, err, super::hook_calls::Construct::CFunction)
            }
            (None, None) => match abi.ret {
                Ty::Unit => {
                    lw.call(vir::Callee::Func(fid), args, None, false);
                    unit()
                }
                t => {
                    let d = lw.temp(t);
                    lw.call(vir::Callee::Func(fid), args, Some(Place::local(d)), false);
                    Operand::Copy(Place::local(d))
                }
            },
            _ => ice("a C function pointer's function returns through memory"),
        };
        lw.sched_export_call(false);
        let v = match vret {
            Ty::Unit => unit(),
            _ if c_call::narrow(cret, wasm) => lw.rvalue_temp(vret, Rvalue::Cast(value, vret)),
            _ => lw.rvalue_temp(vret, Rvalue::Use(value)),
        };
        lw.terminate(Terminator::Return(v));
        lw.scopes.clear();
        let _ = span;
        // One function may be converted to several C function types (an arrow C calls with more
        // arguments than it takes): each has its own C function, named by the type.
        let sym = format!(
            "{}$cfn{}",
            lw.cx.instance_symbol(&name, &[]),
            lw.cx.type_symbol(f)
        );
        let mut func = lw.finish(sym, params, vret);
        func.stops_unwind = true;
        func
    }

    /// The value in the `Result` at `res` (of a function returning `ret` that may throw `err`),
    /// or, for an error, its report as uncaught and the end of the process.
    pub(super) fn ok_or_uncaught(
        &mut self,
        res: vir::Local,
        ret: TyId,
        err: TyId,
        made: super::hook_calls::Construct,
    ) -> Operand {
        let rty = self.cx.intern(TyKind::Result(ret, err));
        let rp = Place::local(res);
        let tag = Operand::Copy(proj(&rp, Proj::Field(0)));
        let is_err = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U8)));
        let (err_bb, ok_bb) = (self.new_block(), self.new_block());
        self.branch(is_err, err_bb, ok_bb);
        self.switch_to(err_bb);
        let ev = self.cx.view(rty, 1);
        let ep = proj(&proj(&rp, Proj::Cast(ev)), Proj::Field(1));
        // On a C library's thread, the program's threads' output first (stdout.velt).
        super::hook_calls::await_output(self, made).emit(self);
        self.report_uncaught(&ep, err);
        self.exit_uncaught();
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(ok_bb);
        match self.cx.ty(ret) {
            Ty::Unit => unit(),
            _ => {
                let ov = self.cx.view(rty, 0);
                Operand::Copy(proj(&proj(&rp, Proj::Cast(ov)), Proj::Field(1)))
            }
        }
    }
}

/// The address of function `fid` as a pointer.
fn vir_ptr(fid: crate::vir::FuncId) -> Operand {
    Operand::Const(crate::vir::Const::Func(fid), Ty::Ptr)
}

/// A function's name without its module path (`app::cmp` → `cmp`), for messages.
fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}
