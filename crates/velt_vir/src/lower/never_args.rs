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
        matches!(self.cx.kind(t), TyKind::Never) && self.never_taken()
    }

    /// Does a function of the program take kept arguments, at the start of its body? Not whether
    /// the hooks are there, which a check of all of std up front has in every program.
    pub(super) fn never_taken(&self) -> bool {
        let hook = velt_common::std_hook!(never_arg);
        let Some(hook) = self.cx.std_hook_if_loaded(hook) else {
            return false;
        };
        super::record::answer("never_taken", (), |o| {
            *self.cx.never_taken.get_or_init(|| {
                (self.cx.hir.all_defs(o).iter()).any(|d| {
                    matches!(d, hir::Def::Fn(f)
                        if f.body.block.stmts.first().is_some_and(|s| takes_kept(s, hook)))
                })
            })
        })
    }

    /// Which `params` of a call through `any` take their numbers as written (`any_method_params`):
    /// all of the program's own function, and those of the std method `std` declared of a type
    /// parameter's type, which keeps no `never` (`keep_any_never`).
    pub(super) fn exact_params(&mut self, std: Option<hir::DefId>, params: &[TyId]) -> Vec<bool> {
        let Some(d) = std else {
            return vec![true; params.len()];
        };
        // The first parameter is `this`.
        let own: Vec<bool> = (self.cx.fn_def(d).params[1..].iter())
            .map(|p| self.takes_type_param(p.ty))
            .collect();
        (own.into_iter().zip(params))
            .map(|(own, &t)| own && !self.takes_never(t))
            .collect()
    }

    /// Is `t`, a parameter's declared type, a type parameter (`K`, `T | null`, a rest `...T[]`)?
    fn takes_type_param(&self, t: TyId) -> bool {
        match self.cx.raw_kind(t) {
            TyKind::Param(_) => true,
            TyKind::Option(x, _) | TyKind::Array(x) => self.takes_type_param(*x),
            _ => false,
        }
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

    /// Lower the first of a body's `stmts`, which take what its call kept for its parameters, and
    /// give their number: before a class's field initializers, which may call another such function.
    pub(super) fn never_params_taken(&mut self, stmts: &[hir::Stmt]) -> usize {
        let hook = velt_common::std_hook!(never_arg);
        let Some(hook) = self.cx.std_hook_if_loaded(hook) else {
            return 0;
        };
        let n = stmts.iter().take_while(|s| takes_kept(s, hook)).count();
        for s in &stmts[..n] {
            self.stmt(s);
        }
        n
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

/// Is `s` the `let` of a kept argument, a call of the hook `hook` (velt_sema `never_params.rs`)?
fn takes_kept(s: &hir::Stmt, hook: hir::DefId) -> bool {
    matches!(&s.kind, hir::StmtKind::Let { init: Some(e), .. }
        if matches!(e.kind, hir::ExprKind::Call { callee: hir::Callee::Def(d, _), .. } if d == hook))
}
