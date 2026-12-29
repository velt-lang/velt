//! Visiting written types: signatures, generic bounds and every type nested in a type.

use crate::ast::{self, TypeExprKind as T};

use super::Visit;

/// Visit `t` and every type inside it.
pub fn walk_type<'a>(t: &'a ast::TypeExpr, v: &mut dyn Visit<'a>) {
    v.ty(t);
    match &t.kind {
        T::Named { args, .. } => args.iter().for_each(|a| walk_type(a, v)),
        T::Array(elem) => walk_type(elem, v),
        T::Tuple { elems: items, .. } | T::Union(items) | T::Intersection(items) => {
            items.iter().for_each(|i| walk_type(i, v))
        }
        T::Indexed { object, key } => {
            walk_type(object, v);
            walk_type(key, v);
        }
        T::GenericFunction { type_params, ty } => {
            walk_generics(type_params, v);
            walk_type(ty, v);
        }
        T::Construct { ty, .. } | T::TupleRest(ty) | T::TupleOptional(ty) => walk_type(ty, v),
        T::Function {
            params,
            ret,
            throws,
            ..
        } => {
            params.iter().for_each(|p| walk_type(p, v));
            walk_type(ret, v);
            if let Some(throws) = throws {
                walk_type(throws, v);
            }
        }
        T::Object(fields) => fields.iter().for_each(|f| walk_type(&f.ty, v)),
        T::IndexSig {
            fields, key, value, ..
        } => {
            fields.iter().for_each(|f| walk_type(&f.ty, v));
            walk_type(&key.ty, v);
            walk_type(value, v);
        }
        T::Callable { sigs, members } => {
            sigs.iter().for_each(|s| walk_sig_types(&s.sig, v));
            walk_type(members, v);
        }
        T::KeyOf(inner) | T::Weak(inner) => walk_type(inner, v),
        T::Conditional(c) => {
            walk_type(&c.check, v);
            walk_type(&c.extends, v);
            walk_type(&c.then, v);
            walk_type(&c.else_, v);
        }
        T::Mapped(m) => {
            walk_type(&m.source, v);
            if let Some(n) = &m.name {
                walk_type(n, v);
            }
            walk_type(&m.value, v);
        }
        T::TemplateLiteral { types, .. } => types.iter().for_each(|t| walk_type(t, v)),
        T::Infer(_) => {}
        T::Predicate { ty, .. } => {
            if let Some(t) = ty {
                walk_type(t, v);
            }
        }
        T::Literal(_) | T::Null | T::Undefined | T::Void | T::Query(_) => {}
    }
}

pub(super) fn opt_type<'a>(t: Option<&'a ast::TypeExpr>, v: &mut dyn Visit<'a>) {
    if let Some(t) = t {
        walk_type(t, v);
    }
}

/// The bounds and the defaults of type parameters (`T extends A & B = C`).
pub(super) fn walk_generics<'a>(generics: &'a [ast::GenericParam], v: &mut dyn Visit<'a>) {
    for g in generics {
        g.bounds.iter().for_each(|b| walk_type(b, v));
        opt_type(g.default.as_ref(), v);
    }
}

/// The types of a signature: type parameter bounds, parameters, return and `throws` types.
pub(super) fn walk_sig_types<'a>(sig: &'a ast::FnSig, v: &mut dyn Visit<'a>) {
    walk_generics(&sig.generics, v);
    sig.params.iter().for_each(|p| walk_type(&p.ty, v));
    opt_type(sig.ret.as_ref(), v);
    opt_type(sig.throws.as_deref(), v);
}

/// The types written inside expression `e` itself (not in its sub-expressions).
pub(super) fn expr_types<'a>(e: &'a ast::Expr, v: &mut dyn Visit<'a>) {
    use ast::ExprKind as E;
    match &e.kind {
        E::Arrow {
            type_params,
            params,
            ret,
            throws,
            ..
        } => {
            walk_generics(type_params, v);
            params.iter().for_each(|p| opt_type(p.ty.as_deref(), v));
            opt_type(ret.as_deref(), v);
            opt_type(throws.as_deref(), v);
        }
        E::Call { type_args, .. } => type_args.iter().for_each(|t| walk_type(t, v)),
        E::New { class: ty, .. }
        | E::Cast { ty, .. }
        | E::InstanceOf { ty, .. }
        | E::StructLit { name: ty, .. } => walk_type(ty, v),
        E::Jsx(el) => element_types(el, v),
        _ => {}
    }
}

/// The type arguments of `el` (`<List<Item> …>`) and of the elements in it, which are no expressions of
/// their own.
fn element_types<'a>(el: &'a ast::JsxElement, v: &mut dyn Visit<'a>) {
    el.type_args.iter().for_each(|t| walk_type(t, v));
    for attr in &el.attrs {
        if let ast::JsxAttr::Named {
            value: Some(ast::JsxAttrValue::Element(inner)),
            ..
        } = attr
        {
            element_types(inner, v);
        }
    }
    for child in &el.children {
        if let ast::JsxChild::Element(inner) = child {
            element_types(inner, v);
        }
    }
}
