//! Iterable object literals (https://veltlang.com/docs/reference/types/ "Iterable object literals"): an object
//! literal whose one member is a `[Symbol.iterator]()` method (`*[Symbol.iterator]()` for a
//! generator; `[Symbol.asyncIterator]()` / `async *[Symbol.asyncIterator]()` for an async
//! iterable). The method is a function value — a generator function expression
//! (`gen_closure.rs`) or an arrow — and the object is the prelude's
//! `IterableObject<T, E>` (`AsyncIterableObject<T, E>`) holding it, an `Iterable<T, E>`
//! whose `[Symbol.iterator]()` calls it:
//!
//! ```text
//! { *[Symbol.iterator](): Generator<T> { body } }
//!   →  { const <iterator#N> = function* (): Iterator<T> { body }; new IterableObject(<iterator#N>) }
//! ```
//!
//! An object literal is plain data in Velt (its type has fields only; the parser makes a plain
//! method a field holding an arrow), so other generator methods, other members next to the
//! iterator method, and `this` in it are errors that say what to write, except where the
//! literal implements an interface with methods (`IterableIterator<T>`, `iface_object.rs`): there
//! the iterator method is a member like the others ([`FnCx::methods_as_values`]), and `this` in
//! it is the object.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, SYMBOL_ASYNC_ITERATOR, SYMBOL_ITERATOR};

use crate::body::consume::Synth;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// An object literal with a method where `exp` is expected: with other members, or `this`
    /// (the object), the method is one of the members of a literal implementing the expected
    /// interface with methods; else an iterable object.
    pub(super) fn method_object_for(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        if let Some(target) = self
            .literal_iface(exp)
            .filter(|_| Self::method_member(props))
        {
            let props = Self::methods_as_values(props);
            return self.iface_object(&props, target, span);
        }
        self.method_object(props, span)
    }

    /// An object literal with a method (see the module docs).
    pub(super) fn method_object(&mut self, props: &[ast::ObjectProp], span: Span) -> hir::Expr {
        let Some(d) = self.iterator_method(props, span) else {
            return self.error_expr(span);
        };
        let is_async = d.sig.name.name == SYMBOL_ASYNC_ITERATOR;
        let f = match d.sig.is_generator {
            true => self.iterator_generator(d, is_async, span),
            false => self.iterator_function(d, is_async, span),
        };
        let Some(f) = f else {
            return self.error_expr(span);
        };
        self.push_scope_until(span.hi);
        let syn = Synth::new(span, self.f.locals.len());
        let mut lets = vec![];
        self.hidden_local(syn.ident(&syn.value), f, false, &mut lets);
        let class = match is_async {
            true => velt_common::std_hook!(async_iterable_object),
            false => velt_common::std_hook!(iterable_object),
        };
        let new = syn.expr(ast::ExprKind::New {
            class: Box::new(ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![syn.ident(class)],
                    args: vec![],
                },
                span: syn.at,
            }),
            args: vec![syn.name(&syn.value)],
        });
        let obj = self.expr(&new, None, Want::Move);
        self.pop_scope();
        self.with_lets(lets, obj)
    }

    /// `props` with each `[Symbol.iterator]()` / `[Symbol.asyncIterator]()` method (the only
    /// methods the parser keeps as methods) as a property holding the function, as the parser
    /// makes other methods: `[Symbol.iterator]: (this) => { … }`, or a generator function for
    /// `*[Symbol.iterator]()`. For a literal implementing an interface (module docs).
    fn methods_as_values(props: &[ast::ObjectProp]) -> Vec<ast::ObjectProp> {
        props
            .iter()
            .map(|p| match p {
                ast::ObjectProp::Method(d) => {
                    ast::ObjectProp::KeyValue(d.sig.name.clone(), method_value(d))
                }
                p => p.clone(),
            })
            .collect()
    }

    /// Does a literal with `props` and an iterator method have other members, or use `this` in
    /// the method?
    fn method_member(props: &[ast::ObjectProp]) -> bool {
        props.len() > 1
            || props.iter().any(|p| match p {
                ast::ObjectProp::Method(d) => this_in(&d.body).is_some(),
                _ => false,
            })
    }

    /// The literal's `[Symbol.iterator]()` / `[Symbol.asyncIterator]()` method, if it is its one
    /// member, takes no parameters and does not use `this`; else reported.
    fn iterator_method<'p>(
        &mut self,
        props: &'p [ast::ObjectProp],
        span: Span,
    ) -> Option<&'p ast::FnDecl> {
        let iterator = |n: &str| n == SYMBOL_ITERATOR || n == SYMBOL_ASYNC_ITERATOR;
        let methods = props.iter().filter_map(|p| match p {
            ast::ObjectProp::Method(d) => Some(d),
            _ => None,
        });
        for d in methods.clone().filter(|d| !iterator(&d.sig.name.name)) {
            self.cx.error(
                Diagnostic::error("generator methods in object literals are not supported", d.sig.name.span)
                    .with_note("TypeScript allows this; Velt doesn't because an object literal is plain data: its type has fields only, and a method is a field holding a function (an iterable object literal, `{ *[Symbol.iterator]() { ... } }`, is the exception); write a property holding a generator function (`name: function* () { ... }`), or declare a class"),
            );
        }
        let d = methods.clone().find(|d| iterator(&d.sig.name.name))?;
        if props.len() > 1 {
            self.cx.error(
                Diagnostic::error(
                    format!("an object literal with a `{}()` method cannot have other members", d.sig.name.name),
                    span,
                )
                .with_note("TypeScript allows this; Velt doesn't because the iterable object holds only the method, which cannot reach the other members (`this` is not the object); use variables instead of the other members, or declare a class that `implements Iterable<T>` with fields"),
            );
            return None;
        }
        if let Some(p) = d.sig.params.first() {
            self.cx.err(
                format!("`{}()` takes no parameters", d.sig.name.name),
                p.span,
            );
            return None;
        }
        if let Some(at) = this_in(&d.body) {
            self.cx.error(
                Diagnostic::error(
                    format!("`this` cannot be used in the `{}()` method of an object literal", d.sig.name.name),
                    at,
                )
                .with_note("TypeScript allows this (`this` is the object); Velt doesn't because the object holds only the method, as a function that sees the variables around it; use those variables, or declare a class that `implements Iterable<T>` and reads its fields"),
            );
            return None;
        }
        Some(d)
    }

    /// `*[Symbol.iterator](): Generator<T> { ... }` as a generator function expression whose
    /// result is `Iterator<T, E>` (`AsyncIterator<T, E>`).
    fn iterator_generator(
        &mut self,
        d: &ast::FnDecl,
        is_async: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let sig = &d.sig;
        if sig.is_async != is_async {
            let fix = match is_async {
                true => "write `async *[Symbol.asyncIterator]()`",
                false => "write `*[Symbol.iterator]()`, or `async *[Symbol.asyncIterator]()` for an async iterable",
            };
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "`{}` does not match the method's key",
                        if sig.is_async { "async *" } else { "*" }
                    ),
                    sig.name.span,
                )
                .with_note(fix),
            );
            return None;
        }
        let (t, e, written) = match &sig.ret {
            Some(t) => {
                let ret = self.resolve(t);
                crate::collect::expr_result_args(self.cx, ret, sig)?
            }
            None => (self.yielded(d, span)?, self.cx.ty.never, false),
        };
        let mut declared = sig.throws.as_ref().map(|t| self.resolve_error(t));
        if written {
            declared = self.cx.join_errors(declared, Some(e));
        }
        let iface = self.iterator_iface(t, e, is_async)?;
        Some(self.gen_closure(d, (iface, t), None, declared, false, span))
    }

    /// The type of the values generator `d`, written without a result type, yields: found by a
    /// check of its body that is undone (`body::yield_infer`). `None`: the body has errors,
    /// which are reported.
    fn yielded(&mut self, d: &ast::FnDecl, span: Span) -> Option<TyId> {
        let unit = self.cx.ty.unit;
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let f = self.gen_closure(d, (unit, unit), None, None, true, span).ty;
        if mark.own_errors(self.cx) {
            return None;
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        let TyKind::FnPtr { ret, .. } = *self.cx.ty.kind(f) else {
            return None;
        };
        self.cx.generator_result(ret)?.1.first().copied()
    }

    /// `[Symbol.iterator](): Iterator<T> { ... }` as an arrow function.
    fn iterator_function(
        &mut self,
        d: &ast::FnDecl,
        is_async: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let sig = &d.sig;
        let want = if is_async {
            "AsyncIterator"
        } else {
            "Iterator"
        };
        let ret = sig.ret.as_ref().map(|t| self.resolve(t));
        let ok = ret.is_some_and(|r| {
            matches!(self.cx.ty.kind(r), TyKind::Dyn(..)) && self.iface_args(r, want).is_some()
        });
        if !ok {
            if !ret.is_some_and(|r| self.cx.ty.is_bottom(r)) {
                self.cx.error(
                    Diagnostic::error(
                        format!("the `{}()` method of an object literal must return `{want}<T>`", sig.name.name),
                        sig.ret.as_ref().map_or(sig.name.span, |t| t.span),
                    )
                    .with_note(format!("declare its result as `{want}<T>` (an iterator class is returned as one), or make it a generator: `*{}(): Generator<T>`", sig.name.name)),
                );
            }
            return None;
        }
        let arrow = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Arrow {
                type_params: vec![].into(),
                params: vec![].into(),
                ret: sig.ret.clone().map(Box::new),
                throws: sig.throws.clone(),
                body: ast::ArrowBody::Block(Box::new((*d.body).clone())),
                is_async: false,
            },
            span,
        };
        Some(self.closure(&arrow, None, true))
    }

    /// `Iterator<t, e>` (`AsyncIterator<t, e>`) as an interface type.
    fn iterator_iface(&mut self, t: TyId, e: TyId, is_async: bool) -> Option<TyId> {
        let name = if is_async {
            "AsyncIterator"
        } else {
            "Iterator"
        };
        let d = self.cx.prelude_iface(name)?;
        Some(self.cx.ty.intern(TyKind::Dyn(d, vec![t, e])))
    }
}

/// Method `d` of an object literal as the function its property holds; with a `this`
/// parameter (`ast::METHOD_THIS`) when its body uses `this`, as the parser gives other methods.
fn method_value(d: &ast::FnDecl) -> ast::Expr {
    let at = Span::new(d.sig.name.span.file, d.sig.name.span.lo, d.sig.name.span.lo);
    let this = this_in(&d.body).map(|_| ast::Ident {
        name: ast::METHOD_THIS.into(),
        span: at,
    });
    if d.sig.is_generator {
        let mut f = d.clone();
        f.sig.name.name = String::new();
        if let Some(name) = this {
            let ty = ast::TypeExpr {
                kind: ast::TypeExprKind::Infer(name.clone()),
                span: at,
            };
            let param = ast::Param {
                name,
                pattern: None,
                ty,
                default: None,
                decorators: vec![],
                optional: false,
                rest: false,
                span: at,
            };
            f.sig.params.insert(0, param);
        }
        return ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Function(Box::new(f)),
            span: d.sig.span,
        };
    }
    let own = d.sig.params.iter().map(|p| ast::ArrowParam {
        name: p.name.clone(),
        pattern: p.pattern.clone(),
        ty: Some(Box::new(p.ty.clone())),
        default: p.default.clone(),
        optional: p.optional,
        rest: p.rest,
    });
    let this = this.map(|name| ast::ArrowParam {
        name,
        pattern: None,
        ty: None,
        default: None,
        optional: false,
        rest: false,
    });
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: this.into_iter().chain(own).collect(),
            ret: d.sig.ret.clone().map(Box::new),
            throws: d.sig.throws.clone(),
            body: ast::ArrowBody::Block(Box::new((*d.body).clone())),
            is_async: d.sig.is_async,
        },
        span: d.sig.span,
    }
}

/// Where `body` uses `this` (nested arrows included: they see the same `this`).
fn this_in(body: &ast::Block) -> Option<Span> {
    struct Find(Option<Span>);
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            if matches!(e.kind, ast::ExprKind::This) && self.0.is_none() {
                self.0 = Some(e.span);
            }
        }
    }
    let wrapped = ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Block(Box::new(body.clone())),
            is_async: false,
        },
        span: body.span,
    };
    let mut f = Find(None);
    velt_syntax::visit::walk_expr(&wrapped, &mut f);
    f.0
}
