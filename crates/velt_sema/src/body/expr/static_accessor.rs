//! `static get x()` and `static set x(v)` (#1579): `C.x` calls the getter and `C.x = v` the
//! setter, as static methods with `this` being `C`, also where a base class of `C` declares
//! them. `this.x` and `super.x` in a static method mean the same.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::defs::member_key;
use crate::hir::{self, DefId, TyId};

impl FnCx<'_, '_> {
    /// `C.prop` where class `d` has a static getter `prop`: its value, the getter run with `this`
    /// being `this_class`. `None` for any other member.
    pub(super) fn static_getter_read(
        &mut self,
        d: DefId,
        this_class: DefId,
        prop: &ast::Ident,
        span: Span,
    ) -> Option<hir::Expr> {
        let (m, ..) = self.find_static(d, &prop.name).ok()?;
        if !self.cx.fn_info(m.def).is_getter {
            return None;
        }
        Some(self.static_accessor_call(d, this_class, prop, &[], span))
    }

    /// A call of the static accessor `key` (`set x` for a setter) of class `d`.
    fn static_accessor_call(
        &mut self,
        d: DefId,
        this_class: DefId,
        key: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        let Ok((m, owner_generics, _)) = self.find_static(d, &key.name) else {
            return self.error_expr(span);
        };
        (self.cx).rec_ref(key.span, crate::ide::record::Target::Def(m.def));
        let name = key.name.strip_prefix("set ").unwrap_or(&key.name);
        let private_to = self.fn_private_to(m.def);
        self.check_private(private_to, name, key.span);
        let def = self.static_def_for(m.def, this_class);
        let cname = self.cx.adt(d).map(|a| a.name.clone()).unwrap_or_default();
        let mut c = self.fn_callable(def, format!("`{cname}.{name}`"), span);
        self.default_unused_owner_slots(&mut c, owner_generics);
        let slots = vec![None; c.slot_names.len()];
        let ck = self.check_call(&c, slots, args, None, span);
        self.def_call(def, ck, span)
    }

    /// The class whose static `object.x` reads, and the one that is `this` there: `C`, `this` and
    /// `super` in a static method.
    fn static_object(&mut self, object: &ast::Expr) -> Option<(DefId, DefId)> {
        match (&strip_parens(object).kind, self.static_this) {
            (ast::ExprKind::This, Some((this, _))) => Some((this, this)),
            (ast::ExprKind::Super, Some((this, declaring))) => {
                let base = self.cx.adt(declaring)?.base?;
                Some((self.cx.class_of(base)?.0, this))
            }
            (ast::ExprKind::Ident(id), _) if !self.is_local_name(&id.name) => {
                match self.lookup_item(&id.name, id.span)? {
                    crate::ctx::Item::Def(d) if self.cx.adt(d).is_some() => Some((d, d)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `super.x` in a static method, of a static getter of the base class.
    pub(super) fn super_static_read(&mut self, prop: &ast::Ident, span: Span) -> Option<hir::Expr> {
        let (this, declaring) = self.static_this?;
        let base = self.cx.adt(declaring)?.base?;
        let (d, _) = self.cx.class_of(base)?;
        self.static_getter_read(d, this, prop, span)
    }

    /// The assignment to `super.x` or to a static accessor; `None` for any other target.
    pub(super) fn class_accessor_assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        self.static_accessor_assign(op, target, value, as_value, span)
            .or_else(|| self.super_assign(op, target, value, as_value, span))
    }

    /// `++` or `--` of the same.
    pub(super) fn class_accessor_update(
        &mut self,
        op: ast::UpdateOp,
        target: &ast::Expr,
        old: bool,
        as_value: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        self.static_accessor_update(op, target, old, as_value, span)
            .or_else(|| self.super_update(op, target, old, as_value, span))
    }

    /// `C.x = v`, `C.x op= v` of a static accessor. `None` for any other target; with `as_value`,
    /// also gives what was assigned.
    pub(super) fn static_accessor_assign(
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
        let (d, this) = self.static_object(object)?;
        if !self.static_accessor(d, &prop.name)? {
            self.cx.error(
                velt_common::Diagnostic::error(
                    format!("cannot assign to `{}`: it is a getter", prop.name),
                    prop.span,
                )
                .with_note(format!(
                    "define a setter `static set {}(v)` to make it assignable",
                    prop.name
                )),
            );
            self.expr(value, None, Want::Borrow);
            return Some(self.error_expr(span));
        }
        let key = ast::Ident {
            name: member_key(&prop.name, true),
            span: prop.span,
        };
        use ast::BinaryOp::{And, Nullish, Or};
        let value = match op {
            None => value.clone(),
            Some(And | Or | Nullish) => {
                let msg = "`&&=`, `||=` and `??=` on a static accessor are not supported yet: write the test and the assignment";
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
            return Some(self.static_accessor_call(d, this, &key, &[value], span));
        }
        let (m, ..) = self.find_static(d, &key.name).ok()?;
        let takes = self.cx.fn_info(m.def).params.first().map(|p| p.ty);
        let generic = |s: &Self, t: TyId| {
            let mut out = vec![];
            crate::types::collect_params(&s.cx.ty, t, &mut out);
            !out.is_empty()
        };
        let h = match takes.filter(|t| !generic(self, *t)) {
            Some(ty) => self.value_for(&value, ty),
            None => self.expr(&value, None, Want::Move),
        };
        let mut stmts = vec![];
        let given = self.temp_ident("#static", h, &mut stmts);
        let set = self.static_accessor_call(d, this, &key, std::slice::from_ref(&given), span);
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Expr(set),
            span,
        });
        let read = self.expr(&given, None, Want::Move);
        Some(self.with_temps_value(stmts, read))
    }

    /// The static accessor `name` of class `d`, of the nearest class that has one: whether it can
    /// be assigned. `None`: it has none.
    fn static_accessor(&mut self, d: DefId, name: &str) -> Option<bool> {
        let mut cur = d;
        for _ in 0..64 {
            let a = self.cx.adt(cur)?;
            let own = |key: &str| {
                let m =
                    (a.methods.get(&crate::defs::static_key(key))).or_else(|| a.methods.get(key));
                m.filter(|m| m.is_static).map(|m| m.def)
            };
            if own(&member_key(name, true)).is_some() {
                return Some(true);
            }
            if let Some(m) = own(name) {
                return self.cx.fn_info(m).is_getter.then_some(false);
            }
            if a.statics.contains_key(name) {
                return None;
            }
            cur = self.cx.class_of(a.base?)?.0;
        }
        None
    }

    /// `C.x++` of a static accessor (`static_accessor_assign`); `old`: its value, the one before,
    /// is used.
    pub(super) fn static_accessor_update(
        &mut self,
        op: ast::UpdateOp,
        target: &ast::Expr,
        old: bool,
        as_value: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member { object, prop, .. } = &strip_parens(target).kind else {
            return None;
        };
        let (d, _) = self.static_object(object)?;
        self.static_accessor(d, &prop.name)?;
        let one = ast::Lit::Int {
            value: 1,
            suffix: None,
        };
        let one = synth(ast::ExprKind::Lit(one), span);
        let bop = match op {
            ast::UpdateOp::Inc => ast::BinaryOp::Add,
            ast::UpdateOp::Dec => ast::BinaryOp::Sub,
        };
        if !old {
            return self.static_accessor_assign(Some(bop), target, &one, as_value, span);
        }
        // `const n = C.x++`: the value read, then written.
        let read = self.expr(target, None, Want::Move);
        let mut stmts = vec![];
        let was = self.temp_ident("#was", read, &mut stmts);
        let next = ast::ExprKind::Binary {
            op: bop,
            lhs: Box::new(was.clone()),
            rhs: Box::new(one),
        };
        let set = self.static_accessor_assign(None, target, &synth(next, span), false, span)?;
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Expr(set),
            span,
        });
        let value = self.expr(&was, None, Want::Move);
        Some(self.with_temps_value(stmts, value))
    }
}
