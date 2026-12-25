//! A value of a `Partial<I>` that is an interface (`crate::synth_ifaces::partial`) used as an object
//! of the `Partial`'s object type, whose keys are known: an object literal of it, which is one of
//! that type, and a spread or a `...rest` of a value, which copies its own properties. A value may
//! be one of the object type, copied as it is, or any object that implements `I`: a class
//! instance, whose methods are on the prototype, or an object literal, which has every member.

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, Nothing, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// The object type of `t`, a `Partial` that is an interface.
    pub(crate) fn partial_object_ty(&self, t: TyId) -> Option<TyId> {
        match self.cx.ty.kind(t) {
            TyKind::Dyn(d, _) => self.cx.partial_object(*d),
            _ => None,
        }
    }

    /// An object literal where such a `Partial` (`target`) is expected: one of its object type,
    /// which it is a view of.
    pub(super) fn partial_literal(
        &mut self,
        props: &[ast::ObjectProp],
        (iface, _, t): &(DefId, Vec<TyId>, TyId),
        span: Span,
    ) -> Option<hir::Expr> {
        let object = self.cx.partial_object(*iface)?;
        let h = self.object_lit(props, Some(object), span);
        let h = self.coerce(h, object);
        Some(self.coerce(h, *t))
    }

    /// The own properties of `h`, a value of such a `Partial`, as a new object of its object type
    /// (module docs); any other value as it is.
    pub(crate) fn partial_own(&mut self, h: hir::Expr) -> hir::Expr {
        let (Some(object), Some(any)) = (self.partial_object_ty(h.ty), self.any_ty()) else {
            return h;
        };
        let Some((d, _)) = self.adt_of(object) else {
            return h;
        };
        let names: Vec<String> = (self.cx.adt(d).into_iter())
            .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
            .collect();
        let span = h.span;
        self.note_copied_methods(h.ty, span);
        let ident = |name: &str| ast::Ident {
            name: name.to_string(),
            span,
        };
        let read = |name: &str| synth(ast::ExprKind::Ident(ident(name)), span);
        self.note_dyn_members();
        self.push_scope();
        let mut stmts = vec![];
        let h = self.share_if_place(h);
        let value = self.named_temp("<partial>", h, &mut stmts);
        let shared = self.share_if_place(value);
        let shared = self.coerce(shared, any);
        let held = self.named_temp("<held>", shared, &mut stmts);
        let exact = self.cx.ty.option_of(object, Nothing::Undefined);
        let exact = self.intrinsic(Intrinsic::AnyToExact, vec![held], exact, span);
        self.named_temp("<exact>", exact, &mut stmts);
        // `const built = {}; if (<has f>) built.f = <partial>.f;` per field.
        let empty = synth(ast::ExprKind::Object(vec![]), span);
        let empty = self.expr_coerce(&empty, object, Want::Move);
        let built = self.named_temp("#built", empty, &mut stmts);
        if let H::Local(l, _) = built.kind {
            self.f.locals[l.0 as usize].mutable = true;
        }
        let unit = self.cx.ty.unit;
        for name in names {
            let key = synth(ast::ExprKind::Lit(ast::Lit::Str(name.clone())), span);
            let (o, k) = (ty::Any::of(read("<held>")), ty::Union::of(key));
            let has = match self.uses_proxy() {
                true => hooks::any_has_own_proxy(o, k),
                false => hooks::any_has_own(o, k),
            };
            let has = has.check(self, span);
            let member = |object: &str| ast::ExprKind::Member {
                object: Box::new(read(object)),
                prop: ident(&name),
                optional: false,
            };
            let write = ast::ExprKind::Assign {
                op: None,
                target: Box::new(synth(member("#built"), span)),
                value: Box::new(synth(member("<partial>"), span)),
            };
            let write = hir::Stmt {
                kind: hir::StmtKind::Expr(self.expr(&synth(write, span), None, Want::Borrow)),
                span,
            };
            let then = super::accessor_rmw::block(vec![write], None, span);
            let els = super::accessor_rmw::block(vec![], None, span);
            let test = H::If {
                cond: Box::new(has),
                then: Box::new(self.mk(H::Block(then), unit, span)),
                els: Box::new(self.mk(H::Block(els), unit, span)),
            };
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Expr(self.mk(test, unit, span)),
                span,
            });
        }
        let own = ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish,
            lhs: Box::new(read("<exact>")),
            rhs: Box::new(read("#built")),
        };
        let value = self.expr_coerce(&synth(own, span), object, Want::Move);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), object, span)
    }

    /// A value of the `Partial` `t` is copied at `span`, its methods with it
    /// (`crate::iface_method_values`).
    fn note_copied_methods(&mut self, t: TyId, span: Span) {
        let TyKind::Dyn(d, _) = *self.cx.ty.kind(t) else {
            return;
        };
        let Some(of) = self.cx.partial_of(d) else {
            return;
        };
        let methods = self.cx.iface(of).map_or(vec![], |i| i.methods.clone());
        for m in methods.into_iter().filter(|m| !m.is_getter) {
            let read = crate::iface_method_values::StoredRead {
                name: m.name,
                read: None,
                span,
                methods: vec![],
                sig: None,
                dynamic: false,
                plain: false,
                partial_of: Some(of),
            };
            self.cx.object_impls.method_values.reads.push(read);
        }
    }
}
