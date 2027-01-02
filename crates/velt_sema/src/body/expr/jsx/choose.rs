//! A component element that could be more than one thing, as a call could: of a component with overloads the
//! first signature that takes the element is meant, and of props that are a union the member its attributes
//! make (`<Pick many={true} value={["a"]} />` for `{ many: false; value: string } | { many: true; value: string[] }`),
//! as `tsc` has it. Once that is known the element is checked as any other is, so the parameters of its arrow
//! functions have that signature's or member's types.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::super::overload_call::Misfits;
use super::super::union_context::wants_context;
use super::attrs::{attr_name, str_lit_ast};
use super::automatic::{Automatic, Factory};
use super::automatic_decl::Declared;
use super::automatic_props::BuiltProps;
use super::children::{child_span, real_children};
use super::component::{callee_ast, synthetic, Component, Second, TypeParams};
use super::intrinsic_tag;
use super::props::ElementProps;
use super::provider::Provider;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};
use crate::overloads::sig_name;
use crate::typeof_generic::set_field;

impl FnCx<'_, '_> {
    /// `<Name …>` whose component has overloads, by the first signature that takes it; `None` where it has none.
    pub(super) fn overloaded_component(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        name: &ast::JsxName,
    ) -> Option<hir::Expr> {
        let sigs = self.tag_signatures(name);
        if sigs.is_empty() {
            return None;
        }
        let tag = name.to_source();
        let of = |s: &mut Self, k: usize| s.one_component(p, el, &sigs[k], &tag);
        Some(
            match self.pick_once(el, None, (last_name(name), sigs.len()), of) {
                Ok(k) => of(self, k),
                Err(misfits) => {
                    self.no_signature(p, el, name, misfits);
                    self.error_expr(el.span)
                }
            },
        )
    }

    /// [`Self::pick_signature`] for `el`, remembered as a call's is (`OverloadAny`): in an element around it, which
    /// is tried itself, it is checked as what it was found to be. Else each level would multiply the work of those
    /// in it. `of`: what is picked where it isn't a signature.
    fn pick_once(
        &mut self,
        el: &ast::JsxElement,
        of: Option<TyId>,
        (name, n): (&str, usize),
        try_one: impl FnMut(&mut Self, usize) -> hir::Expr,
    ) -> Result<usize, Misfits> {
        let mut inside = vec![];
        values_in(el, &mut inside);
        let named = inside.into_iter().flat_map(|e| self.named_local_types(e));
        let key = (el.span, of, None, named.collect());
        if let Some(known) = self.overload_any.elements.get(&key) {
            return known.clone();
        }
        let picked = self.pick_signature(name, n, try_one);
        self.overload_any.elements.insert(key, picked.clone());
        picked
    }

    /// No signature of the component `name` takes `el`: why each doesn't.
    fn no_signature(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        name: &ast::JsxName,
        misfits: Misfits,
    ) {
        let n = misfits.len();
        let whys = (misfits.into_iter().zip(1..))
            .map(|((why, _), k)| format!("overload {k} of {n}: {why}"));
        let tag = name.to_source();
        let what = format!("no overload of component <{tag}> takes this element");
        self.fits_none(name.span(), what, whys);
        // (What is wrong in the element is said already.)
        let said = self.cx.diags.len();
        self.jsx_loose(p, el);
        self.cx.diags.truncate(said);
    }

    /// The signatures of the component `name` as tags of their own, if it has overloads: an overloaded function's
    /// (`crate::overloads`), or the parts of a value with several call signatures (`crate::typeof_generic`).
    pub(super) fn tag_signatures(&mut self, name: &ast::JsxName) -> Vec<ast::JsxName> {
        let callee = callee_ast(name);
        if self.named_fn(&callee).is_none() {
            let parts = (self.peek_ty(&callee)).and_then(|t| self.cx.overload_set_parts(t));
            let of = match name {
                ast::JsxName::Member(parts) => parts.clone(),
                ast::JsxName::Ident(id) | ast::JsxName::Namespaced(_, id) => vec![id.clone()],
            };
            let part = |k| {
                let field = ast::Ident {
                    name: set_field(k),
                    span: callee.span,
                };
                ast::JsxName::Member(of.iter().cloned().chain([field]).collect())
            };
            return (0..parts.map_or(0, |p| p.len())).map(part).collect();
        }
        if !self.cx.has_overloads {
            return vec![];
        }
        let signature = |k: usize| {
            let mut name = name.clone();
            let last = match &mut name {
                ast::JsxName::Ident(id) | ast::JsxName::Namespaced(_, id) => id,
                ast::JsxName::Member(parts) => parts.last_mut()?,
            };
            last.name = sig_name(&last.name, k);
            Some(name)
        };
        let mut sigs = vec![];
        while let Some(sig) = signature(sigs.len()) {
            if self.named_fn(&callee_ast(&sig)).is_none() {
                break;
            }
            sigs.push(sig);
        }
        sigs
    }

    /// The props of `el` for a component whose props are a union: those of the member they make, as the union.
    /// `None` where the union has no object type; `Some(None)` after an error.
    pub(super) fn union_props(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        c: &Component,
        tag: &str,
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<Option<ElementProps>> {
        let union = self.hint(Some(c.props))?;
        let members = match self.members_given(p, el, union)? {
            Ok(members) => members,
            Err(()) => return Some(None),
        };
        let member = match members[..] {
            [m] => m,
            _ => {
                let of = |s: &mut Self, k: usize| {
                    let params = s.params_for(&c.type_params, members[k]);
                    s.props_as(p, el, (members[k], &params), tag, &mut vec![]);
                    s.error_expr(el.span)
                };
                match self.pick_once(el, Some(union), ("", members.len()), of) {
                    Ok(k) => members[k],
                    Err(misfits) => {
                        if let Some(made) = self.props_of_literal(p, el, c, union) {
                            return Some(Some(made));
                        }
                        self.no_member(el, tag, c.props, (&members, misfits));
                        return Some(None);
                    }
                }
            }
        };
        let params = self.params_for(&c.type_params, member);
        let made = self.props_as(p, el, (member, &params), tag, lets);
        Some(made.map(|mut made| {
            let whole = self.cx.subst(c.props, &made.type_args);
            made.props = self.jsx_coerce(made.props, whole, "in the props");
            made
        }))
    }

    /// The members of `union` the attributes of `el` may make by their literals and names, one or more. `None`
    /// where it is none of object types; `Err` after an error.
    #[allow(clippy::type_complexity)] // whether it is one, and which
    fn members_given(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        union: TyId,
    ) -> Option<Result<Vec<TyId>, ()>> {
        let mut members = self.cx.union_members(union)?;
        members.retain(|m| self.object_fields(*m).is_some());
        if members.is_empty() {
            return None;
        }
        let given = given(p, el);
        Some(match self.union_member_for(&given, union) {
            Err(()) => Err(()),
            Ok(Some(m)) if members.contains(&m) => Ok(vec![m]),
            Ok(_) => {
                let left = self.members_of_shape(&members, &given);
                Ok(if left.is_empty() { members } else { left })
            }
        })
    }

    /// What `el` is checked against under an automatic runtime, where its component has overloads or props that
    /// are a union. That is asked for the types of its arrow functions' parameters alone: an element without
    /// such ones is taken whatever it gives (`declared_of`). That is `decl`, with the component's type `params`, else. With
    /// how many of these it has where a signature is meant ([`Self::of_signature`]); `None` after an error.
    pub(super) fn chosen_props(
        &mut self,
        (p, a, f): (&Provider, &Automatic, &Factory),
        el: &ast::JsxElement,
        tag: &str,
        (decl, params): (Declared, TypeParams),
    ) -> Option<(Declared, TypeParams, Option<usize>)> {
        let name = el.name.as_ref().filter(|n| intrinsic_tag(n).is_none());
        let Some(name) = name.filter(|_| wants_types(el)) else {
            return Some((decl, params, None));
        };
        let sigs = self.tag_signatures(name);
        let overloaded = !sigs.is_empty();
        // The function itself last: what its signatures don't take is given to it as before.
        let (signatures, mut of_signatures) = (sigs.len(), 0);
        let callees = sigs.iter().chain([name]).map(callee_ast);
        // Each one's props, or the members of them: the type and its parameters.
        let mut all: Vec<(TyId, TypeParams)> = vec![];
        let mut union = None;
        for (k, callee) in callees.enumerate() {
            if k == signatures {
                of_signatures = all.len();
            }
            let c = self.component_of(callee, tag, Second::Any)?;
            let props = self.hint(Some(c.props)).unwrap_or(c.props);
            let Some(members) = self.members_given(p, el, props) else {
                all.push((c.props, c.type_params));
                continue;
            };
            union = Some(c.props);
            for m in members.ok()? {
                all.push((m, self.params_for(&c.type_params, m)));
            }
        }
        if !overloaded && union.is_none() {
            return Some((decl, params, None));
        }
        let of = |s: &mut Self, k: usize| {
            let (ty, params) = &all[k];
            if let Some(decl) = s.component_props_decl(a, *ty, &params.names, tag, name.span()) {
                s.element_props(p, f, el, decl, params, tag, None, false);
            }
            s.error_expr(el.span)
        };
        let picked = match all.len() {
            1 => 0,
            n => match self.pick_once(el, None, (last_name(name), n), of) {
                Ok(k) if overloaded && k >= of_signatures => return Some((decl, params, None)),
                Ok(k) => k,
                Err(mut misfits) => {
                    match union.filter(|_| !overloaded) {
                        Some(union) => {
                            let members: Vec<TyId> = all.iter().map(|m| m.0).collect();
                            self.no_member(el, tag, union, (&members, misfits));
                        }
                        None => {
                            misfits.truncate(of_signatures);
                            self.no_signature(p, el, name, misfits);
                        }
                    }
                    return None;
                }
            },
        };
        let own = overloaded.then_some(params.names.len());
        let (ty, params) = all.swap_remove(picked);
        let decl = self.component_props_decl(a, ty, &params.names, tag, name.span())?;
        Some((decl, params, own))
    }

    /// `props` as they are given to a function with `own` type parameters, where they were checked against one of
    /// its signatures: what that one's type parameters are says nothing of the function's.
    pub(super) fn of_signature(&mut self, mut props: BuiltProps, own: Option<usize>) -> BuiltProps {
        if let Some(own) = own.filter(|_| !props.type_args.contains(&self.cx.ty.error)) {
            let unknown = self.cx.any.map(|defs| TyKind::Dyn(defs.unknown, vec![]));
            let unknown = unknown.map_or(self.cx.ty.error, |k| self.cx.ty.intern(k));
            (props.type_args, props.inferred) = (vec![unknown; own], vec![None; own]);
        }
        props
    }

    /// The props of `el` as the object literal a call would be given, where that is a `union` as a whole though
    /// of no one member: a union spread (`<Pick {...props} />`), or names of two members. Not with children,
    /// whose value is the element's affair.
    fn props_of_literal(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        c: &Component,
        union: TyId,
    ) -> Option<ElementProps> {
        if !real_children(&el.children).is_empty() || !c.type_params.names.is_empty() {
            return None;
        }
        let literal = synthetic(ast::ExprKind::Object(given(p, el)), el.span);
        let of = |s: &mut Self, _: usize| {
            let h = s.expr(&literal, Some(union), Want::Move);
            s.jsx_coerce(h, c.props, "in the props")
        };
        let of_literal = Some(self.cx.ty.unit);
        self.pick_once(el, of_literal, ("", 1), of).ok()?;
        Some(ElementProps {
            props: of(self, 0),
            type_args: vec![],
            key: self.jsx_key(p, el),
            extra: vec![],
        })
    }

    /// The type parameters `params` where the props are `member`: one it doesn't mention is given by nothing, and
    /// is `unknown`.
    fn params_for(&mut self, params: &TypeParams, member: TyId) -> TypeParams {
        let unknown = self.cx.any.map(|defs| TyKind::Dyn(defs.unknown, vec![]));
        let unknown = unknown.map(|k| self.cx.ty.intern(k));
        let defaults = (0..params.names.len()).map(|k| {
            let param = TyKind::Param(k as u32);
            let mentioned = self.cx.ty.any_in(member, &mut |_, t| *t == param);
            let default = params.defaults.get(k).copied().flatten();
            default.or(unknown.filter(|_| !mentioned))
        });
        TypeParams {
            defaults: defaults.collect(),
            names: params.names.clone(),
        }
    }

    /// No member of `union`, the props of component `tag`, takes what `el` gives: why each of these doesn't.
    fn no_member(
        &mut self,
        el: &ast::JsxElement,
        tag: &str,
        union: TyId,
        (members, misfits): (&[TyId], Misfits),
    ) {
        let shown = self.cx.display(union);
        let whys: Vec<String> = (misfits.into_iter().zip(members))
            .map(|((why, _), m)| format!("`{}`: {why}", self.cx.display(*m)))
            .collect();
        let what = format!("the props of component <{tag}> fit no member of `{shown}`");
        let at = el.name.as_ref().map_or(el.span, |n| n.span());
        self.fits_none(at, what, whys.into_iter());
    }

    fn fits_none(&mut self, at: Span, what: String, whys: impl Iterator<Item = String>) {
        let error = whys.fold(Diagnostic::error(what, at), |d, why| d.with_note(why));
        self.cx.error(error);
    }
}

/// Is there an arrow function in `el` with a parameter without a type?
fn wants_types(el: &ast::JsxElement) -> bool {
    let attr = |a: &ast::JsxAttr| match a {
        ast::JsxAttr::Named {
            value: Some(ast::JsxAttrValue::Expr { expr, .. }),
            ..
        } => wants_context(expr),
        _ => false,
    };
    let child = |c: &ast::JsxChild| match c {
        ast::JsxChild::Expr { expr: Some(e), .. } => wants_context(e),
        _ => false,
    };
    el.attrs.iter().any(attr) || el.children.iter().any(child)
}

/// The expressions written in `el` and the elements in it.
fn values_in<'e>(el: &'e ast::JsxElement, out: &mut Vec<&'e ast::Expr>) {
    for a in &el.attrs {
        match a {
            ast::JsxAttr::Spread { expr, .. }
            | ast::JsxAttr::Named {
                value: Some(ast::JsxAttrValue::Expr { expr, .. }),
                ..
            } => out.push(expr),
            ast::JsxAttr::Named {
                value: Some(ast::JsxAttrValue::Element(inner)),
                ..
            } => values_in(inner, out),
            ast::JsxAttr::Named { .. } => {}
        }
    }
    for c in &el.children {
        match c {
            ast::JsxChild::Expr { expr: Some(e), .. } | ast::JsxChild::Spread { expr: e, .. } => {
                out.push(e);
            }
            ast::JsxChild::Element(inner) => values_in(inner, out),
            ast::JsxChild::Text { .. } | ast::JsxChild::Expr { expr: None, .. } => {}
        }
    }
}

/// The name of the function `name` names.
fn last_name(name: &ast::JsxName) -> &str {
    match name {
        ast::JsxName::Member(parts) => parts.last().map_or("", |id| &id.name),
        ast::JsxName::Ident(id) | ast::JsxName::Namespaced(_, id) => &id.name,
    }
}

/// What `el` gives its component, as the object literal `tsc` has for it. Of the children only that there are
/// some is told.
fn given(p: &Provider, el: &ast::JsxElement) -> Vec<ast::ObjectProp> {
    let attrs = el.attrs.iter().filter(|a| !super::key::is_key(a));
    let mut given: Vec<ast::ObjectProp> = attrs
        .map(|a| match a {
            ast::JsxAttr::Spread { expr, .. } => ast::ObjectProp::Spread(expr.clone()),
            ast::JsxAttr::Named { name, value, span } => {
                let (name, at) = attr_name(name);
                let value = match value {
                    None => synthetic(ast::ExprKind::Lit(ast::Lit::Bool(true)), *span),
                    Some(ast::JsxAttrValue::Str { value, span }) => str_lit_ast(value, *span),
                    Some(ast::JsxAttrValue::Expr { expr, .. }) => expr.clone(),
                    Some(ast::JsxAttrValue::Element(inner)) => {
                        synthetic(ast::ExprKind::Jsx(inner.clone()), inner.span)
                    }
                };
                ast::ObjectProp::KeyValue(ast::Ident { name, span: at }, value)
            }
        })
        .collect();
    if let Some(first) = real_children(&el.children).first() {
        let span = child_span(first);
        let name = p.children_field.clone();
        let children = synthetic(ast::ExprKind::Array(vec![]), span);
        given.push(ast::ObjectProp::KeyValue(
            ast::Ident { name, span },
            children,
        ));
    }
    given
}
