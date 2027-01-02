//! `super(args)` (base constructor, a root-level statement of a derived constructor, before
//! any use of `this`), `super.method(args)` (the base implementation, called directly) and
//! `super.x` of an accessor (the base's getter or setter, called so).

use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{self, Callee, ExprKind as H, PassMode, TyId, TyKind};
use velt_common::{Diagnostic, Span};

impl FnCx<'_, '_> {
    /// `super(args)`: the base class constructor on `this`, a root-level statement of a
    /// constructor (`body::ctor`). A base class without a constructor makes it `Lit(Unit)`.
    pub(super) fn super_ctor_call(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        let base = self.this_base();
        // Taken: a `super(...)` among the arguments is not a statement of its own.
        let ok = std::mem::take(&mut self.f.super_ok);
        let Some(base) = base.filter(|_| ok) else {
            self.misplaced_super(base.is_some(), span);
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        self.f.super_called = true;
        let (bd, bargs) = self.cx.class_of(base).expect("ICE: base class");
        let Some(ctor) = self.cx.adt(bd).and_then(|a| a.ctor) else {
            self.f.before_super = false;
            if !args.is_empty() {
                self.cx.err(
                    "the base class has no constructor; `super()` takes no arguments",
                    span,
                );
            }
            return self.unit_expr(span);
        };
        let owner = self.cx.fn_info(ctor).owner.expect("ICE: ctor owner");
        let ctor_ty = self.ancestor(base, owner);
        let ctor_args = match self.cx.ty.kind(ctor_ty) {
            TyKind::Adt(_, a) => a.clone(),
            _ => bargs,
        };
        let c = self.fn_callable(ctor, "the base class constructor".into(), span);
        let slots = ctor_args.iter().map(|t| Some(*t)).collect();
        self.holds_args(false);
        let ck = self.check_call(&c, slots, args, None, span);
        // What the base constructor makes of the class's own type parameters (#6841).
        for p in &c.params {
            let t = self.cx.subst(p.ty, &ck.type_args);
            self.note_wrapper_passed(p.span, t);
        }
        // The arguments run before the base constructor: `this` is usable after it.
        self.f.before_super = false;
        let this = self.this_expr(Want::BorrowMut, span);
        let recv = self.receiver(this, Some(ctor_ty), PassMode::BorrowMut, false);
        let mut all = vec![recv];
        all.extend(ck.args);
        self.throw_src(ThrowSrc::Call(ctor, ck.type_args.clone(), span));
        // The field initializers of this class (and of those between it and `owner`) run
        // right after the base constructor returns (lowering's ctor_init.rs).
        let this_ty = self.this_ty();
        for s in self.class_default_throws(this_ty, Some(owner), span) {
            self.throw_src(s);
        }
        let kind = H::Call {
            callee: Callee::Def(ctor, ck.type_args),
            args: all,
        };
        let call = self.mk(kind, self.cx.ty.unit, span);
        let call = self.noting_regex_tables(call, ctor, args);
        self.guarded_call(call, ck.guard)
    }

    /// The error for a `super(args)` that is not a root-level statement of a derived class's
    /// constructor (or is a second one), saying where it is.
    fn misplaced_super(&mut self, derived: bool, span: Span) {
        if self
            .f
            .super_silent
            .iter()
            .any(|s| s.lo <= span.lo && span.hi <= s.hi)
        {
            // Its `if` was reported as a whole (`body::ctor`).
            self.f.super_called = true;
            self.f.before_super = false;
            return;
        }
        let msg = if self.f.kind == FnKind::Closure {
            "`super(...)` cannot be called inside a closure; call it as a statement of the constructor's body"
        } else if !derived {
            "`super(...)` is only available in a constructor of a class that `extends` another"
        } else if self.f.kind != FnKind::Ctor {
            "`super(...)` can only be called by the constructor itself, not by a closure or method"
        } else if self.f.super_called {
            "`super(...)` is called once, as a statement of the constructor's body"
        } else if self.f.stmt_depth > 1 {
            "`super(...)` must run exactly once on every path: a statement of the constructor's body itself, or one in each branch of an `if` / `else`, not in a loop, `try`, `switch` or a branch the other path skips"
        } else {
            "`super(...)` must be a statement of its own in the constructor's body, not part of an expression"
        };
        let d = Diagnostic::error(msg, span);
        let d = match derived && self.f.kind == FnKind::Ctor {
            true => d.with_note(
                "the base constructor and this class's field initializers run there, exactly once on every path",
            ),
            false => d,
        };
        self.cx.error(d);
        // Reported here: not again as a missing call, nor every later `this` as a use before it.
        if self.f.kind == FnKind::Ctor {
            self.f.super_called = true;
            self.f.before_super = false;
        } else if let Some(ctor) = self.outer.iter_mut().rev().find(|f| f.kind == FnKind::Ctor) {
            ctor.super_called = true;
        }
    }

    /// `super.method(args)`: the base class's implementation, called directly.
    pub(super) fn super_method_call(
        &mut self,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if let Some((this, declaring)) = self.static_this {
            // In a static method: the base class's static, with `this` unchanged.
            let base = self.cx.adt(declaring).and_then(|a| a.base);
            if let Some((bd, _)) = base.and_then(|b| self.cx.class_of(b)) {
                return self.static_call_as(bd, this, prop, type_args, args, exp, span);
            }
        }
        let Some(base) = self.this_base() else {
            self.cx.err(
                "`super` is only available in classes that `extends` another",
                span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let (bd, bargs) = self.cx.class_of(base).expect("ICE: base");
        let found = crate::collect::lookup_method(self.cx, bd, &bargs, &prop.name);
        if found.as_ref().is_none_or(|f| f.is_static()) {
            // A method an `extend` block gives the base class (or one of its bases).
            if let Some(super::method::Resolved::Def {
                def,
                slots,
                recv_ty,
                is_static: false,
            }) = self.base_extension_method(base, &prop.name)
            {
                let recv = self.this_expr(Want::Borrow, span);
                self.cx.note_place(|p| p.super_calls.push(span));
                return self.def_method_call(recv, def, slots, recv_ty, type_args, args, exp, span);
            }
        }
        let Some(found) = found.filter(|f| !f.is_static()) else {
            self.cx.err(
                format!("no method `{}` in the base class", prop.name),
                prop.span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        };
        let recv = match self.this_before_super() {
            true => {
                self.cx.err(
                    "'super' must be called before accessing a property of 'super' in the constructor of a derived class",
                    span,
                );
                self.error_expr(span)
            }
            false => self.this_expr(Want::Borrow, span),
        };
        let def = found.def();
        if self.cx.abstract_methods.contains(&def) {
            self.cx.err(
                format!(
                    "abstract method `{}` cannot be called through `super`: it has no implementation (TypeScript's TS2513)",
                    prop.name
                ),
                prop.span,
            );
            self.check_args_loose(args);
            return self.error_expr(span);
        }
        self.cx
            .rec_ref(prop.span, crate::ide::record::Target::Def(def));
        let private_to = self.fn_private_to(def);
        self.check_private(private_to, &prop.name, prop.span);
        let owner_args = found.owner_args();
        let slots = self
            .cx
            .fn_info(def)
            .generics
            .names
            .iter()
            .enumerate()
            .map(|(i, _)| owner_args.get(i).copied())
            .collect();
        let recv_ty = found.recv_ty(self.cx);
        self.cx.note_place(|p| p.super_calls.push(span));
        self.def_method_call(recv, def, slots, recv_ty, type_args, args, exp, span)
    }

    /// Is this code in a derived class's constructor (or a closure in one) before its
    /// `super(...)` call, where `this` is not usable yet?
    pub(crate) fn this_before_super(&self) -> bool {
        self.f.before_super || self.outer.iter().any(|f| f.before_super)
    }

    /// Base class type of the enclosing method's `this`, also in the arrow functions of one.
    pub(crate) fn this_base(&mut self) -> Option<TyId> {
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        let this = frames
            .filter_map(|f| Some(f.locals[f.scopes.first()?.names.get("this")?.0 as usize].ty))
            .next()?;
        self.cx.base_of(this)
    }

    /// `super.prop` of an accessor: the base class's getter, called directly. `None` where the
    /// base class has no getter of the name.
    pub(super) fn super_property(&mut self, prop: &ast::Ident, span: Span) -> Option<hir::Expr> {
        if self.static_this.is_some() {
            return self.super_static_read(prop, span);
        }
        self.base_getter(&prop.name)?;
        Some(self.super_method_call(prop, &[], &[], None, span))
    }

    /// Has the base class a getter `name`?
    fn base_getter(&mut self, name: &str) -> Option<()> {
        if self.static_this.is_some() {
            return None;
        }
        let base = self.this_base()?;
        let (bd, bargs) = self.cx.class_of(base)?;
        let found = crate::collect::lookup_method(self.cx, bd, &bargs, name)?;
        (!found.is_static() && self.cx.fn_info(found.def()).is_getter).then_some(())
    }

    /// `super.f(args)`: the base class's method, or a call of what its getter `f` returns.
    pub(super) fn super_call(
        &mut self,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        match self.super_property(prop, span) {
            Some(f) => self.getter_called(f, prop, type_args, args, exp, span),
            None => self.super_method_call(prop, type_args, args, exp, span),
        }
    }

    /// A call of `f`, the value of the getter `prop`.
    pub(super) fn getter_called(
        &mut self,
        f: hir::Expr,
        prop: &ast::Ident,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if self.callable_value(f.ty) || self.cx.ty.is_bottom(f.ty) {
            return self.call_value_with(f, type_args, args, exp, span);
        }
        self.cx.err(
            format!("`{}` is a getter, not a method", prop.name),
            prop.span,
        );
        self.check_args_loose(args);
        self.error_expr(span)
    }

    /// `super.prop++` (`super_assign`); `old`: its value, the one before, is used.
    pub(super) fn super_update(
        &mut self,
        op: ast::UpdateOp,
        target: &ast::Expr,
        old: bool,
        as_value: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member { object, .. } = &strip_parens(target).kind else {
            return None;
        };
        if !matches!(object.kind, ast::ExprKind::Super) {
            return None;
        }
        if old {
            let msg = "the value of `super.x++` is not supported yet: read `super.x` first, then write `super.x = …`";
            self.cx.err(msg, span);
            return Some(self.error_expr(span));
        }
        let one = ast::Lit::Int {
            value: velt_common::U128::new(1),
            suffix: None,
        };
        let op = match op {
            ast::UpdateOp::Inc => ast::BinaryOp::Add,
            ast::UpdateOp::Dec => ast::BinaryOp::Sub,
        };
        let one = synth(ast::ExprKind::Lit(one), span);
        self.super_assign(Some(op), target, &one, as_value, span)
    }

    /// `super.prop = value` and `super.prop op= value`: the base class's setter, called directly
    /// with `this`. `None` for any other target; with `as_value`, also gives what was assigned.
    pub(super) fn super_assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &strip_parens(target).kind
        else {
            return None;
        };
        if !matches!(object.kind, ast::ExprKind::Super) {
            return None;
        }
        let key = ast::Ident {
            name: format!("set {}", prop.name),
            span: prop.span,
        };
        let base = self.this_base().filter(|_| self.static_this.is_none());
        let Some(base) = base.filter(|b| self.has_setter(*b, &prop.name)) else {
            // One with a getter alone: the error of `this.x = …`.
            if !base.is_some_and(|b| self.reject_getter_assign(b, prop)) {
                self.cx.err(
                    format!(
                        "`super.{0} = …` calls a setter of the base class, which has none for `{0}`",
                        prop.name
                    ),
                    span,
                );
            }
            self.expr(value, None, Want::Borrow);
            return Some(self.error_expr(span));
        };
        use ast::BinaryOp::{And, Nullish, Or};
        let value = match op {
            None => value.clone(),
            Some(And | Or | Nullish) => {
                let msg = "`&&=`, `||=` and `??=` on `super.x` are not supported yet: write the test and `super.x = …`";
                self.cx.err(msg, span);
                return Some(self.error_expr(span));
            }
            Some(op) => {
                let kind = ast::ExprKind::Binary {
                    op,
                    lhs: Box::new(target.clone()),
                    rhs: Box::new(value.clone()),
                };
                synth(kind, span)
            }
        };
        if !as_value {
            return Some(self.super_method_call(&key, &[], &[value], None, span));
        }
        let mut stmts = vec![];
        let h = match self.setter_param_ty(base, &prop.name) {
            Some(ty) => self.value_for(&value, ty),
            None => self.expr(&value, None, Want::Move),
        };
        let given = self.temp_ident("#super", h, &mut stmts);
        let set = self.super_method_call(&key, &[], std::slice::from_ref(&given), None, span);
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Expr(set),
            span,
        });
        let read = self.expr(&given, None, Want::Move);
        Some(self.with_temps_value(stmts, read))
    }

    /// The type of the enclosing method's `this` (the error type outside methods).
    pub(crate) fn this_ty(&mut self) -> TyId {
        match self
            .f
            .scopes
            .first()
            .and_then(|s| s.names.get("this").copied())
        {
            Some(l) => self.local_ty(l),
            None => self.cx.ty.error,
        }
    }
}
