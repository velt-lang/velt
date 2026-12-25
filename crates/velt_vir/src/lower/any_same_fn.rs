//! The closure sema makes to call a function held as `any` as an `F` (velt_sema
//! `generic_conversions.rs`, `(a, …) => f(a, …)`) when the `any` holds a function of `F`'s own
//! parameters and result that throws nothing (#5958).
//!
//! What a call through `any` may throw is inferred for the whole program, so `F` differs from the
//! function's own type once an object with a method that throws is held as `any` anywhere, and the
//! exact test before the closure fails (`AnyToExact`). A call through `any` then puts each
//! argument and the result in a box. The closure tests for the function's own type first and calls
//! it with its parameters as they are.
//!
//! The test names a table, so it is only made for a type that values held as `any` have
//! (`Boxing::direct_fns`): a program without one compiles as before.

use velt_sema::hir::{self, DefId, ExprKind as H, FnDef, FnWrapped, PassMode, TyId, TyKind};

use super::closure::fn_wrappers::Wrapper;
use super::glue::VtableKey;
use super::operand::proj;
use super::{FnLower, ScopeKind};
use crate::vir::{BinOp, Operand, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Before the body of closure `f` (`def`), the call without boxes where it can be one (module
    /// docs). Continues where the `any` holds anything else.
    pub(super) fn call_same_fn(&mut self, def: DefId, f: &FnDef) {
        let Some(want) = self.own_fn_type(def, f) else {
            return;
        };
        self.cx.note_fn_asked(want);
        if !self.cx.boxing.direct_fns.contains(&self.cx.ph_rep(want)) {
            return;
        }
        let held = &f.captures[0];
        let any = f.body.locals[held.inner.0 as usize].ty;
        let read = |local, ty, mode| hir::Expr {
            kind: H::Local(local, mode),
            ty,
            span: f.span,
        };
        self.push_scope(ScopeKind::Block);
        let v = self.expr(&read(held.inner, any, hir::UseMode::Borrow));
        let t = self.sub(any);
        let (data, desc) = self.any_parts(v, t);
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let table = self.vtable_addr(VtableKey::Impl(imp, want));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(same, yes, no);
        self.switch_to(yes);
        let vt = self.cx.ty(want);
        let at = self.operand_place(data, Ty::Ptr);
        let at = proj(&at, Proj::Deref(vt));
        let word = |lw: &mut Self, k| {
            let word = Operand::Copy(proj(&at, Proj::Field(k)));
            lw.rvalue_temp(Ty::Ptr, Rvalue::Use(word))
        };
        let (code, env) = (word(self, 0), word(self, 1));
        let args: Vec<hir::Expr> = (f.params[f.captures.len()..].iter())
            .map(|p| {
                let mode = match p.mode {
                    PassMode::Copy => hir::UseMode::Copy,
                    _ => hir::UseMode::Borrow,
                };
                read(p.local, p.ty, mode)
            })
            .collect();
        let ret = self.sub(f.ret);
        let out = self.call_ptr(code, env, &args, None, (ret, None, None));
        // It goes to the caller.
        if let Operand::Copy(p) = &out {
            self.take_temp(&p.clone());
        }
        let out = (!self.cx.is_unit(ret)).then_some(out);
        self.emit_return(out);
        self.pop_scope();
        self.switch_to(no);
    }

    /// The type of `f`, the closure calling a function held as `any`, but that throws nothing,
    /// where `f` may throw and takes and gives values as such a function does.
    fn own_fn_type(&mut self, def: DefId, f: &FnDef) -> Option<TyId> {
        self.throws?;
        // One with a rest entry passes on arguments its type doesn't list.
        let Some(FnWrapped::Local(_)) = self.cx.hir.fn_wrappers().get(&def) else {
            return None;
        };
        let Some(Wrapper::CapturedAny) = self.cx.fn_wrapper(def) else {
            return None;
        };
        let params = &f.params[f.captures.len()..];
        let plain = (params.iter())
            .all(|p| p.mode != PassMode::Owned && !f.body.locals[p.local.0 as usize].boxed);
        if !plain || !passes_each(f, params.len()) {
            return None;
        }
        let params: Vec<TyId> = params.iter().map(|p| self.sub(p.ty)).collect();
        let ret = self.sub(f.ret);
        // Code that several types share (shape/) calls a function of each of them.
        if params.iter().chain([&ret]).any(|&t| self.cx.mentions_ph(t)) {
            return None;
        }
        // A promise is handed on as the call through `any` leaves it.
        if self.cx.is_never(ret) || matches!(self.cx.kind(ret), TyKind::Promise(..)) {
            return None;
        }
        let throws = self.cx.intern(TyKind::Never);
        let want = self.cx.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        });
        self.cx.class_object_tag(want).is_none().then_some(want)
    }
}

/// Is the body of `f` the call of the `any` with each of its `n` parameters (not the elements of a
/// rest parameter)?
fn passes_each(f: &FnDef, n: usize) -> bool {
    let block = &f.body.block;
    let mut e = match (block.stmts.as_slice(), &block.value) {
        ([], Some(v)) => v.as_ref(),
        ([s], None) => match &s.kind {
            hir::StmtKind::Return(Some(v)) | hir::StmtKind::Expr(v) => v,
            _ => return false,
        },
        _ => return false,
    };
    loop {
        let H::Call { callee, args } = &e.kind else {
            return false;
        };
        match (callee, args.as_slice()) {
            (hir::Callee::Intrinsic(hir::Intrinsic::AnyApply), [_, _, rest @ ..]) => {
                let own = |(a, p): (&hir::Expr, &hir::Param)| given(a) == Some(p.local);
                let params = &f.params[f.captures.len()..];
                return rest.len() == n && rest.iter().zip(params).all(own);
            }
            // The result converted.
            (_, [x]) => e = x,
            _ => return false,
        }
    }
}

/// The local whose value `e` puts into an `any`, shared or not.
fn given(e: &hir::Expr) -> Option<hir::LocalId> {
    match &e.kind {
        H::ToDyn { expr, .. } => given(expr),
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share | hir::Intrinsic::Clone),
            args,
        } => match args.as_slice() {
            [x] => given(x),
            _ => None,
        },
        H::Local(l, _) => Some(*l),
        _ => None,
    }
}
