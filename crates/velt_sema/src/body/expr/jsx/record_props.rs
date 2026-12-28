//! The props of a component whose props type has an index signature next to named members
//! (`{ id: string; [k: string]: any }`, `Props & Record<string, unknown>`; `crate::index_signatures`):
//! a record, which has no fields to fill. They are the object literal `{ ...o, id: "a", children }`
//! of the element's attributes, spreads and children, of that type: every attribute is one of its
//! keys, in JavaScript's order, and one its value type doesn't take is an error.

use velt_common::Span;
use velt_syntax::ast;

use super::super::attrs::{attr_name, str_lit_ast};
use super::super::children::real_children;
use super::super::component::{synthetic, Component};
use super::super::key::is_key;
use super::super::provider::Provider;
use super::{ElementProps, ExtraAttr, Filled};
use crate::body::{FnCx, Want};
use crate::hir;

impl FnCx<'_, '_> {
    /// [`Self::component_props`] of a props type that is a record with named members.
    pub(super) fn record_props(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        c: &Component,
        tag_span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<ElementProps> {
        // The provider's own (`JSX.IntrinsicAttributes`), unless the props name them.
        let mut filled = Filled::provided(self.common_attrs(p));
        let (mut parts, mut written, mut provided) = (vec![], vec![], vec![]);
        for (seq, a) in el.attrs.iter().enumerate().filter(|(_, a)| !is_key(a)) {
            match a {
                ast::JsxAttr::Spread { expr, .. } => {
                    parts.push(ast::ObjectProp::Spread(expr.clone()))
                }
                ast::JsxAttr::Named { name, value, span } => {
                    let (n, at) = attr_name(name);
                    if written.contains(&n) {
                        self.cx.err(
                            "JSX elements cannot have multiple attributes with the same name.",
                            at,
                        );
                        continue;
                    }
                    let own = self.cx.record_view_member(c.props, &n).is_some();
                    if !own && Self::common_field(&filled, &n).is_some() {
                        provided.push((seq, n.clone(), at, value, *span));
                    } else {
                        let name = ast::Ident {
                            name: n.clone(),
                            span: at,
                        };
                        let value = attr_ast(value, *span);
                        parts.push(ast::ObjectProp::KeyValue(name, value));
                    }
                    written.push(n);
                }
            }
        }
        let kids = real_children(&el.children);
        if let Some(children) = children_ast(&kids, el.span) {
            let name = ast::Ident {
                name: p.children_field.clone(),
                span: children.span,
            };
            parts.push(ast::ObjectProp::KeyValue(name, children));
        }
        let literal = synthetic(ast::ExprKind::Object(parts), tag_span);
        let props = self.expr(&literal, Some(c.props), Want::Move);
        let props = self.coerce(props, c.props);
        let props = self.moved_temp(props, lets);
        for (seq, n, at, value, span) in provided {
            let ty = Self::common_field(&filled, &n).map(|f| f.2);
            let (h, _) = self.attr_value(p, value, ty, span);
            self.push_extra(p, &mut filled, (&n, at), h, (seq, None));
        }
        self.missing_common(tag_span, &filled);
        let extra = (filled.extra.into_iter())
            .map(|e| ExtraAttr {
                name: e.name,
                span: e.span,
                value: e.value,
                absent_if_null: e.absent_if_null,
            })
            .collect();
        Some(ElementProps {
            props,
            type_args: vec![],
            key: self.jsx_key(p, el),
            extra,
        })
    }
}

/// The value of an attribute, written as an expression.
fn attr_ast(value: &Option<ast::JsxAttrValue>, span: Span) -> ast::Expr {
    match value {
        None => synthetic(ast::ExprKind::Lit(ast::Lit::Bool(true)), span),
        Some(ast::JsxAttrValue::Str { value, span }) => str_lit_ast(value, *span),
        Some(ast::JsxAttrValue::Expr { expr, .. }) => expr.clone(),
        Some(ast::JsxAttrValue::Element(el)) => {
            synthetic(ast::ExprKind::Jsx(Box::new(el.clone())), el.span)
        }
    }
}

/// The children `kids`, written as an expression: the only one itself, several as an array.
fn children_ast(kids: &[&ast::JsxChild], span: Span) -> Option<ast::Expr> {
    let one = |c: &ast::JsxChild| match c {
        ast::JsxChild::Text { value, span } => str_lit_ast(value, *span),
        ast::JsxChild::Expr { expr: Some(e), .. } | ast::JsxChild::Spread { expr: e, .. } => {
            e.clone()
        }
        ast::JsxChild::Expr { expr: None, span } => {
            synthetic(ast::ExprKind::Lit(ast::Lit::Undefined), *span)
        }
        ast::JsxChild::Element(el) => synthetic(ast::ExprKind::Jsx(Box::new(el.clone())), el.span),
    };
    match kids {
        [] => None,
        [only] => Some(one(only)),
        all => {
            let all = all.iter().map(|c| one(c)).collect();
            Some(synthetic(ast::ExprKind::Array(all), span))
        }
    }
}
