//! `<C … />` where `C` writes its JSX to an output (`write.rs`): `C(props, out)`. `C` is
//! - a function `(props: P, out: Out) => void`, or `(out: Out) => void` without props, declared or
//!   any value of that type (also an object with that call signature), whatever made it;
//! - a function that returns JSX: its second definition, which writes it
//!   (`collect/jsx_written.rs`).
//!
//! The attributes, children and key are evaluated as for the runtime's `jsxComponent`, before the
//! call. Where JSX is a value, the first kind is `jsxWritten((out) => C(props, out))`, its props
//! evaluated at once.

use velt_common::Span;
use velt_syntax::ast;

use super::component::{callee_ast, synthetic, Component, ComponentFn, TypeParams};
use super::key::is_key;
use super::props::ElementProps;
use super::provider::Provider;
use super::write::{ident, Writer, Writing};
use super::write_fn::OUT_PARAM;
use super::write_later::Later;
use crate::body::{FnCx, LocalKind, Want};
use crate::collect::jsx_written;
use crate::hir::{self, Callee, DefId, ExprKind as H, StmtKind as S, TyId};

/// What writes a tag's JSX.
enum WrittenBy {
    /// A function declared as one that writes.
    Declared(DefId),
    /// The second definition of one that returns JSX.
    Second(DefId),
    /// A value with these parameters.
    Value(Vec<TyId>),
}

impl FnCx<'_, '_> {
    /// Writes `<C … />` in place; false (nothing checked) when it is a value for the runtime.
    pub(super) fn write_component(
        &mut self,
        t: &mut Writing<'_>,
        el: &ast::JsxElement,
        name: &ast::JsxName,
    ) -> bool {
        // (`jsxComponentAttributes` takes a value.)
        if t.p.component_attrs.is_some() {
            return false;
        }
        let Some(by) = self.written_by(&t.w, name) else {
            return false;
        };
        // (Which of its signatures is meant is known for a value: choose.rs.)
        if !matches!(by, WrittenBy::Value(_)) && !self.tag_signatures(name).is_empty() {
            return false;
        }
        let callee = callee_ast(name);
        let (d, c) = match by {
            WrittenBy::Declared(d) | WrittenBy::Second(d) => (Some(d), self.written_fn(d, callee)),
            WrittenBy::Value(params) => {
                self.end_markup(t, el.span);
                let callee = self.held_tag(callee, &mut t.stmts);
                (None, self.written_value(&params, callee))
            }
        };
        self.jsx_key_before(t, el);
        // (Given already.)
        let mut el = std::borrow::Cow::Borrowed(el);
        if t.w.key.is_some() && el.attrs.iter().any(is_key) {
            el.to_mut().attrs.retain(|a| !is_key(a));
        }
        let el = &*el;
        let mut lets = vec![];
        let Some(made) = self.component_props(t.p, el, &c, &name.to_source(), &mut lets) else {
            self.jsx_loose(t.p, el);
            return true;
        };
        self.end_markup(t, el.span);
        t.stmts.extend(lets);
        let ComponentFn::Named {
            callee,
            takes_props,
            ..
        } = c.func
        else {
            unreachable!("ICE: a tag that writes is named")
        };
        let mut props = made.props;
        if !self.only_reads(&made.key) {
            // After the props, as in `jsx(C, props, key)`.
            props = self.moved_temp(props, &mut t.stmts);
            t.run(made.key);
        }
        let call = match d {
            Some(d) => {
                let mut args = vec![];
                args.extend(takes_props.then_some(props));
                args.push(self.output(&t.w, el.span));
                self.call_as(d, made.type_args, args, el.span)
            }
            None => self.call_by_name(&callee, takes_props.then_some(props), &mut t.stmts, el.span),
        };
        t.run(call);
        true
    }

    /// `<C … />` as a value, where `C` only writes.
    pub(super) fn written_as_value(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        name: &ast::JsxName,
    ) -> Option<hir::Expr> {
        let w = p.writer?;
        let callee = callee_ast(name);
        let tag = name.to_source();
        let mut lets = vec![];
        let c = match self.written_by(&w, name)? {
            WrittenBy::Declared(d) => self.written_fn(d, callee),
            WrittenBy::Value(params) => {
                let callee = self.held_tag(callee, &mut lets);
                self.written_value(&params, callee)
            }
            WrittenBy::Second(_) => return None,
        };
        // The `key` a runtime is told of is written before the component, and evaluated after the props.
        let mut el = std::borrow::Cow::Borrowed(el);
        let told = w
            .key
            .and_then(|d| Some((d, el.attrs.iter().find(|a| is_key(a))?.clone())));
        if told.is_some() {
            el.to_mut().attrs.retain(|a| !is_key(a));
        }
        let el = &*el;
        let Some(ElementProps { props, key, .. }) =
            self.component_props(p, el, &c, &tag, &mut lets)
        else {
            self.jsx_loose(p, el);
            return Some(self.error_expr(el.span));
        };
        let ComponentFn::Named {
            callee,
            takes_props,
            ..
        } = c.func
        else {
            unreachable!("ICE: a tag that writes is named")
        };
        let mut args = vec![];
        if takes_props {
            args.push(self.named_props(props, &mut lets, el.span));
        }
        if !self.only_reads(&key) {
            let span = key.span;
            let kind = S::Expr(key);
            lets.push(hir::Stmt { kind, span });
        }
        let mut parts = vec![];
        if let Some((d, ast::JsxAttr::Named { value, span, .. })) = told {
            let (h, _) = self.attr_value(p, &value, None, span);
            let (name, args) = (
                "jsxWriteKey".to_string(),
                vec![self.held_part(h, &mut lets)],
            );
            parts.push(Later::Call {
                d,
                name,
                args,
                span,
            });
        }
        args.push(ident(OUT_PARAM, el.span));
        parts.push(Later::Component(call_of(
            callee,
            &el.type_args,
            args,
            el.span,
        )));
        let call = self.written_by_parts(&w, p, parts, el.span);
        Some(self.with_lets(lets, call))
    }

    /// The tag `callee` as it is before its props are evaluated, as `jsx(C, props)` reads it: one that
    /// they may change, a `let` or a field, is held in a variable, declared in `lets`.
    fn held_tag(&mut self, callee: ast::Expr, lets: &mut Vec<hir::Stmt>) -> ast::Expr {
        let stays = self.checked_alone_as(&callee, |cx, h| cx.tag_stays(&h));
        if stays != Some(false) {
            return callee;
        }
        let h = self.expr(&callee, None, Want::Move);
        let name = ast::Ident {
            name: self.made_up_name("tag"),
            span: callee.span,
        };
        let held = ident(&name.name, name.span);
        let local = self.declare_local_mut(&name, h.ty, LocalKind::Let, false);
        let span = h.span;
        lets.push(hir::Stmt {
            kind: S::Let {
                local,
                init: Some(h),
            },
            span,
        });
        held
    }

    /// Is `h` a variable that nothing assigns, here or in the function it is captured from?
    fn tag_stays(&self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Local(l, _) => !self.captured_from(*l, |f, l| f.locals[l.0 as usize].mutable),
            H::Global(d) => self.cx.global(*d).is_some_and(|g| !g.mutable),
            _ => false,
        }
    }

    /// What writes the tag `name`, if anything does.
    fn written_by(&mut self, w: &Writer, name: &ast::JsxName) -> Option<WrittenBy> {
        let callee = callee_ast(name);
        if let Some((d, _)) = self.named_fn(&callee) {
            let f = self.cx.fn_info(d);
            if f.is_async || f.is_generator {
                return None;
            }
            let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
            if f.ret == self.cx.ty.unit && self.takes_output(&params, w.out) {
                return Some(WrittenBy::Declared(d));
            }
            return jsx_written::second_of(self.cx, d).map(WrittenBy::Second);
        }
        let ty = self.checked_alone(&callee)?.ty;
        let params = self.void_params(ty)?;
        (self.takes_output(&params, w.out)).then_some(WrittenBy::Value(params))
    }

    /// Are these `(props, out)` or `(out)`, `out` the output `of` or a class it extends? (A
    /// package's functions may write to the outputs of several runtimes.)
    fn takes_output(&mut self, params: &[TyId], of: TyId) -> bool {
        let (([out], alone) | ([_, out], alone)) = (params, params.len() == 1) else {
            return false;
        };
        *out == of || (!alone || self.is_class(*out)) && self.fits(of, *out)
    }

    fn written_fn(&mut self, d: DefId, callee: ast::Expr) -> Component {
        let c = self.fn_callable(d, String::new(), callee.span);
        let params: Vec<TyId> = c.params.iter().map(|p| p.ty).collect();
        Component {
            type_params: TypeParams {
                names: c.slot_names,
                defaults: c.defaults,
            },
            ..self.written_value(&params, callee)
        }
    }

    /// The tag `callee` as one that takes `params`, the last its output.
    fn written_value(&mut self, params: &[TyId], callee: ast::Expr) -> Component {
        let takes_props = params.len() == 2;
        let props = match takes_props {
            true => self.cx.reduce_known_intersection(params[0]),
            false => self.cx.anon_type(&[], self.module),
        };
        Component {
            func: ComponentFn::Named {
                callee,
                takes_props,
                takes_out: true,
            },
            props,
            ret: self.cx.ty.unit,
            type_params: TypeParams::default(),
            is_async: false,
            identity: String::new(),
        }
    }

    /// `d<type_args>(args)`, its arguments checked.
    fn call_as(
        &mut self,
        d: DefId,
        type_args: Vec<TyId>,
        args: Vec<hir::Expr>,
        span: Span,
    ) -> hir::Expr {
        let c = self.fn_callable(d, String::new(), span);
        let args: Vec<hir::Expr> = (args.into_iter().zip(&c.params))
            .map(|(h, p)| {
                let ty = self.cx.subst(p.ty, &type_args);
                self.coerce(h, ty)
            })
            .collect();
        self.note_async_args(d, &args);
        let ret = self.cx.subst(c.ret, &type_args);
        self.call_throws(d, &type_args, ret, span);
        let callee = Callee::Def(d, type_args);
        self.mk(H::Call { callee, args }, ret, span)
    }

    /// `callee(props, out)` of a value, checked as a call is.
    fn call_by_name(
        &mut self,
        callee: &ast::Expr,
        props: Option<hir::Expr>,
        lets: &mut Vec<hir::Stmt>,
        span: Span,
    ) -> hir::Expr {
        let mut args = vec![];
        if let Some(props) = props {
            args.push(self.named_props(props, lets, span));
        }
        args.push(ident(OUT_PARAM, span));
        self.expr_stmt(&call_of(callee.clone(), &[], args, span))
    }

    /// `props` in a variable, declared in `lets`, that no source can name; and its name.
    fn named_props(
        &mut self,
        props: hir::Expr,
        lets: &mut Vec<hir::Stmt>,
        span: Span,
    ) -> ast::Expr {
        let name = self.made_up_name("props");
        let e = ident(&name, span);
        let name = ast::Ident { name, span };
        let local = self.declare_local_mut(&name, props.ty, LocalKind::Let, false);
        let init = Some(props);
        lets.push(hir::Stmt {
            kind: S::Let { local, init },
            span,
        });
        e
    }
}

/// `callee<type_args>(args)`; the type arguments are those written at a tag, `<C<T> … />`.
fn call_of(
    callee: ast::Expr,
    type_args: &[ast::TypeExpr],
    args: Vec<ast::Expr>,
    span: Span,
) -> ast::Expr {
    let call = ast::ExprKind::Call {
        callee: Box::new(callee),
        type_args: type_args.to_vec(),
        args,
        optional: false,
    };
    synthetic(call, span)
}
