//! `x instanceof Function`: whether `x` is a function. `x instanceof Object`, `Object` the global
//! one: whether `x` is an object, as every object, array and function of a program inherits from
//! `Object.prototype`, but for a record made by `Object.create(null)`.

use velt_common::Span;
use velt_syntax::ast;

use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H, TyId, TyKind};

/// `Intrinsic::AnyTag` of a function; that of an object follows it, those of primitives,
/// `null` and `undefined` come before.
const FIRST_OBJECT_TAG: u128 = 6;

impl Ctx<'_> {
    /// Is `d` the prelude's `Object`?
    pub(crate) fn is_object_class(&self, d: DefId) -> bool {
        self.prelude_adt("Object") == Some(d)
    }
}

impl FnCx<'_, '_> {
    /// The test (module docs) of the checked operand `s` for `class`; `s` back where that is not
    /// `Object`, or where TypeScript rejects it, a primitive.
    pub(super) fn object_test(
        &mut self,
        class: DefId,
        s: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.cx.is_object_class(class) {
            return Err(s);
        }
        let s = self.without_trap_vars(s);
        let inner = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        let members = self.cx.union_members(inner).unwrap_or_else(|| vec![inner]);
        // A record `Object.create(null)` made is told when the program runs.
        let no_proto = self.cx.has_null_prototypes();
        let record = self.cx.prelude_adt("Record").filter(|_| no_proto);
        let open = |cx: &Ctx, t: TyId| match cx.ty.kind(t) {
            TyKind::Param(_) => true,
            TyKind::Adt(d, _) => Some(*d) == record,
            _ => cx.dynamic(t).is_some(),
        };
        if members.iter().any(|&t| open(self.cx, t)) {
            let Some(any) = self.any_ty() else {
                return Err(s);
            };
            let s = match self.cx.dynamic(s.ty) {
                Some(_) => s,
                None => self.coerce(s, any),
            };
            return Ok(match no_proto {
                true => self.has_object_proto(s, any, span),
                false => self.object_tag(s, span),
            });
        }
        if !members.iter().any(|&t| self.cx.is_object_ty(t)) {
            return Err(s);
        }
        let test = self.type_test(s, &|cx, t| cx.is_object_ty(t), &|_| false, span);
        Ok(test.expr)
    }

    /// Is `ty`, after `instanceof`, the global `Function`, a type but no class of Velt's?
    pub(crate) fn is_function_ctor(&mut self, ty: &ast::TypeExpr) -> bool {
        let ast::TypeExprKind::Named { path, args } = &ty.kind else {
            return false;
        };
        path.len() == 1
            && path[0].name == "Function"
            && args.is_empty()
            && !self.env.params.contains(&path[0].name)
            && self.instanceof_class_quiet(ty).is_none()
            && self.ctor_value_named(ty).is_none()
            && {
                let t = self.resolve(ty);
                self.cx.dynamic(t) == Some(Dynamic::Function)
            }
    }

    /// `s instanceof Function`: `typeof s === "function"`, which TypeScript refuses for a value of
    /// a primitive type.
    pub(super) fn function_test(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        if self.cx.ty.is_bottom(s.ty) {
            return self.bottom_operand(vec![], s, span);
        }
        let inner = self.cx.ty.core(s.ty).unwrap_or(s.ty);
        let members = self.cx.union_members(inner).unwrap_or_else(|| vec![inner]);
        // An open one's object is known per instantiation (`T`, `Partial<T>`).
        if !members
            .iter()
            .any(|&t| self.open_member(t) || self.cx.is_object_ty(t))
        {
            let tn = self.cx.display(s.ty);
            self.cx.err(
                format!("`instanceof` needs an object, found `{tn}`"),
                s.span,
            );
            return self.error_expr(span);
        }
        if !members.iter().any(|&t| self.open_member(t)) {
            let is = |cx: &Ctx, t: TyId| cx.typeof_tag(t) == "function";
            return self.type_test(s, &is, &|_| false, span).expr;
        }
        let s = match (self.cx.dynamic(s.ty), self.any_ty()) {
            (None, Some(any)) => self.coerce(s, any),
            _ => s,
        };
        self.typeof_test_of(s, "function", false, span)
    }

    /// Does the dynamic value `s` hold an object or a function?
    fn object_tag(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let (i64_, b) = (self.cx.ty.i64, self.cx.ty.bool_);
        let tag = self.intrinsic(hir::Intrinsic::AnyTag, vec![s], i64_, span);
        let first = self.mk(
            H::Lit(hir::Lit::Int(velt_common::U128::new(FIRST_OBJECT_TAG))),
            i64_,
            span,
        );
        let kind = H::Binary {
            op: hir::BinOp::GtEq,
            lhs: Box::new(tag),
            rhs: Box::new(first),
        };
        self.mk(kind, b, span)
    }

    /// `{ const v = s; <v holds an object> && "__proto__" in v }`.
    fn has_object_proto(&mut self, s: hir::Expr, any: TyId, span: Span) -> hir::Expr {
        self.push_scope();
        let mut stmts = vec![];
        let s = match s.ty == any {
            true => s,
            false => self.coerce(s, any),
        };
        let name = ast::Ident {
            name: "#object".into(),
            span,
        };
        let v = self.hidden_local(name.clone(), s, false, &mut stmts);
        let read = self.mk(H::Local(v, hir::UseMode::Borrow), any, span);
        let cond = self.object_tag(read, span);
        let node = |kind: ast::ExprKind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span,
        };
        let key = ast::ExprKind::Lit(ast::Lit::Str("__proto__".into()));
        // In parentheses: a bare literal without a node id asks for a field's presence flag.
        let key = ast::ExprKind::Paren(Box::new(node(key)));
        let has = node(ast::ExprKind::Binary {
            op: ast::BinaryOp::In,
            lhs: Box::new(node(key)),
            rhs: Box::new(node(ast::ExprKind::Ident(name))),
        });
        let b = self.cx.ty.bool_;
        let then = self.expr(&has, Some(b), Want::Move);
        let els = self.mk(H::Lit(hir::Lit::Bool(false)), b, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let value = self.mk(kind, b, span);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), b, span)
    }
}
