//! The arguments of parameters declared `never` (velt_sema `never_params.rs`, #5414): the compiled
//! call has no place for them, so the caller keeps them (std/lang/hooks/never_args.velt) and the
//! function takes them as it starts. They are kept last, when the call's other arguments are
//! evaluated and converted, as doing that may call another such function.

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::{cint, FnLower};
use crate::vir::{self, BinOp, Callee, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Is `t` the type of a parameter whose argument is kept, in a program whose functions take
    /// one?
    pub(super) fn takes_never(&mut self, t: TyId) -> bool {
        let hook = velt_common::std_hook!(never_pass);
        matches!(self.cx.kind(t), TyKind::Never) && self.cx.std_hook_if_loaded(hook).is_some()
    }

    /// Keep the arguments of a call's `argv` for those of `params` that take one.
    pub(super) fn keep_any_never(&mut self, argv: vir::Local, argc: vir::Local, params: &[TyId]) {
        let mut kept = vec![];
        for (k, &p) in params.iter().enumerate() {
            if !self.takes_never(p) {
                continue;
            }
            let any = self.cx.any_ty();
            let vt = self.cx.ty(any);
            let v = Place::local(self.temp(vt));
            self.any_nothing_into(Nothing::Undefined, &v);
            let (at, n) = (cint(k as i128, Ty::U64), Operand::Copy(Place::local(argc)));
            let has = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, at.clone(), n));
            let (yes, done) = (self.new_block(), self.new_block());
            self.branch(has, yes, done);
            self.switch_to(yes);
            let arg = self.any_arg_place(argv, at);
            self.assign(v.clone(), Rvalue::Use(Operand::Copy(arg)));
            self.goto(done);
            self.switch_to(done);
            kept.push(v);
        }
        self.keep_never(kept);
    }

    /// The value sema keeps for a parameter with the argument `a`, if it is one.
    fn never_value<'e>(&self, a: &'e hir::Expr) -> Option<&'e hir::Expr> {
        let hir::ExprKind::Call {
            callee: hir::Callee::Def(d, _),
            args,
        } = &a.kind
        else {
            return None;
        };
        let hook = self
            .cx
            .std_hook_if_loaded(velt_common::std_hook!(never_pass));
        (hook == Some(*d)).then(|| args.first()).flatten()
    }

    /// Does one of `args` keep a value?
    pub(super) fn keeps_never(&self, args: &[hir::Expr]) -> bool {
        args.iter().any(|a| self.never_value(a).is_some())
    }

    /// Evaluate the argument `a` where it keeps a value: into `kept`, for
    /// [`keep_never`](Self::keep_never), and the scope's until then. `false`: any other argument.
    pub(super) fn never_arg(&mut self, a: &hir::Expr, kept: &mut Vec<Place>) -> bool {
        let Some(value) = self.never_value(a) else {
            return false;
        };
        let v = self.consume(value);
        if !self.dead() {
            let t = self.sub(value.ty);
            let vt = self.cx.ty(t);
            let p = Place::local(self.copy_to_temp(v, vt));
            self.own_place(p.clone(), t);
            kept.push(p);
        }
        true
    }

    /// Keep the values `kept` for the function called next, which takes them.
    pub(super) fn keep_never(&mut self, kept: Vec<Place>) {
        let hook = velt_common::std_hook!(never_pass);
        let Some(hook) = self.cx.std_hook_if_loaded(hook) else {
            return;
        };
        for (i, p) in kept.into_iter().enumerate() {
            self.take_temp(&p);
            let f = self.cx.func_for(hook, vec![]);
            let at = self.addr(p);
            let first = Operand::Const(vir::Const::Bool(i == 0), Ty::Bool);
            self.call(Callee::Func(f), vec![at, first], None, false);
        }
    }
}
