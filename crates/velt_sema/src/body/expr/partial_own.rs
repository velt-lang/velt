//! A value of a `Partial<I>` that is an interface (`crate::synth_ifaces::partial`) used as an object
//! of the `Partial`'s object type, whose keys are known: an object literal of it, which is one of
//! that type, and a spread or a `...rest` of a value, which copies its own properties. A value may
//! be one of the object type, copied as it is, or any object that implements `I`: a class
//! instance, whose methods are on the prototype, or an object literal, which has every member.

use velt_common::Span;
use velt_syntax::ast;

use super::iface_object::Slot;
use super::setters::synth;
use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, DefId, ExprKind as H, Intrinsic, Nothing, TyId, TyKind};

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
        // `const built = {}; for (const k in <held>) { if (k === "f") built.f = <partial>.f; … }`:
        // its keys in the object's own order.
        let empty = synth(ast::ExprKind::Object(vec![]), span);
        let empty = self.expr_coerce(&empty, object, Want::Move);
        let built = self.named_temp("<built>", empty, &mut stmts);
        if let H::Local(l, _) = built.kind {
            self.f.locals[l.0 as usize].mutable = true;
        }
        let syn = Synth::new(span, self.f.locals.len());
        let copies = names.iter().map(|name| {
            let key = syn.expr(ast::ExprKind::Lit(ast::Lit::Str(name.clone())));
            let cond = syn.binary(ast::BinaryOp::StrictEq, syn.name("<key>"), key);
            let write = syn.expr(ast::ExprKind::Assign {
                op: None,
                target: Box::new(syn.member(syn.name("<built>"), name)),
                value: Box::new(syn.member(syn.name("<partial>"), name)),
            });
            syn.stmt(ast::StmtKind::If {
                cond: Box::new(cond),
                then: syn.block(vec![syn.expr_stmt(write)]),
                els: None,
            })
        });
        // As the parser makes a `for...in` (`loop_source::for_in_object`).
        let keys = syn.call(
            syn.member(syn.name("Object"), "keys"),
            vec![syn.name("<held>")],
        );
        let each = syn.stmt(ast::StmtKind::ForOf {
            kind: ast::VarKind::Const,
            pattern: Box::new(syn.ident_pat("<key>")),
            iter: Box::new(keys),
            body: syn.block(copies.collect()),
            is_await: false,
        });
        self.stmt(&each, &mut stmts);
        let own = ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish,
            lhs: Box::new(read("<exact>")),
            rhs: Box::new(read("<built>")),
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

    /// The struct `d` of an object literal of `iface` keeps an optional field left out apart from
    /// one that holds `undefined`, in a program where that shows
    /// (`field_inference::any_partial_converted`). Its slots are those of the interface's
    /// `n_methods` methods, then its fields.
    pub(super) fn absent_apart(
        &mut self,
        (iface, d): (DefId, DefId),
        slots: &[Option<Slot>],
        n_methods: usize,
    ) {
        if !crate::field_inference::any_partial_converted(self.cx) {
            return;
        }
        let optional = (self.cx.iface(iface).into_iter())
            .flat_map(|i| &i.fields)
            .map(|f| f.optional);
        let held: Vec<u32> = (slots[n_methods..].iter().zip(optional))
            .filter_map(|(s, optional)| match s {
                Some(Slot::Value(j)) if optional => Some(*j),
                _ => None,
            })
            .collect();
        let a = self.cx.adt_mut(d);
        let class = a.kind == hir::AdtKind::Class;
        for j in held {
            let f = &mut a.fields[j as usize];
            (f.optional, f.declared_only) = (true, class);
        }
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
                own: None,
                dynamic: false,
                plain: false,
                partial_of: Some(of),
            };
            self.cx.object_impls.method_values.reads.push(read);
        }
    }
}
