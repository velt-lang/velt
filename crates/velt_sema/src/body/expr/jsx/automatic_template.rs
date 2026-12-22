//! SSR precompile through an automatic runtime (docs/internals/contracts/jsx.md "SSR precompile of
//! an automatic runtime"): a runtime that exports `jsx`/`jsxs` and also `jsxTemplate`, `jsxEscape`,
//! `jsxAttr` and `jsxSoleChild` (sigx) gets the template lowering of `precompile` for its host
//! elements. What differs from the provider contract:
//!
//! - attributes are checked as `tsc` checks them (`JSX.IntrinsicElements[tag]`, `automatic_decl`)
//!   and every one goes through `jsxAttr(name, value)`: the runtime's own rules decide what is
//!   written (sigx writes `className` as `class` and leaves out `on*` handlers), so no attribute is
//!   folded at compile time;
//! - an element with an attribute the runtime needs (`jsxRuntimeAttributes`: a `ref`, a model, a
//!   directive), a `children` attribute, or children `tsc` would check against a typed `children`
//!   field stays a `jsx()` call;
//! - components and fragments in a template are `jsx()` slots; any child that is not text is a
//!   slot as it is (`jsxTemplate` normalizes it), and an element's only such child is
//!   `jsxSoleChild(v)`.

use velt_syntax::ast;

use super::attrs::{attr_name, Attr};
use super::automatic::Automatic;
use super::children::real_children;
use super::precompile::precompilable;
use super::provider::Provider;
use crate::body::FnCx;
use crate::hir::{self, TyId};
use crate::ide::record::Target;

impl FnCx<'_, '_> {
    /// Host element `el` as a template of automatic runtime `p`, or `None` when it is not
    /// precompiled (it is then lowered as a `jsx()` call).
    pub(super) fn automatic_precompiled(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
    ) -> Option<hir::Expr> {
        let pc = p.precompile.filter(|pc| pc.automatic)?;
        let name = el.name.as_ref()?;
        let tag = super::intrinsic_tag(name)?;
        if !self.template_ok(p, el, &tag) {
            return None;
        }
        Some(self.jsx_template(p, pc, el, &tag, name.span()))
    }

    /// Can host element `el` be written into a template of runtime `p`?
    pub(super) fn template_ok(&mut self, p: &Provider, el: &ast::JsxElement, tag: &str) -> bool {
        if !precompilable(p, el, tag) {
            return false;
        }
        let Some(a) = p.automatic.as_ref() else {
            return true;
        };
        let children_attr = el.attrs.iter().any(|at| match at {
            ast::JsxAttr::Named { name, .. } => attr_name(name).0 == p.children_field,
            ast::JsxAttr::Spread { .. } => false,
        });
        !children_attr && self.children_unchecked(a, &p.children_field, tag)
    }

    /// Are the children of `tag` unchecked by `tsc`: no `JSX.ElementChildrenAttribute`, or
    /// attributes `JSX.IntrinsicElements[tag]` (a field, a template-literal or an index signature,
    /// as `tag_props` finds them) that take `children` as a dynamic type (`any`, sigx's)? Looked up
    /// without reporting anything: an unknown tag is the generic lowering's to report.
    fn children_unchecked(&mut self, a: &Automatic, field: &str, tag: &str) -> bool {
        if !a.children_checked {
            return true;
        }
        let mut by_index = None;
        for t in a.intrinsics.clone() {
            let Some(decl) = self.declared_of(t, String::new()) else {
                continue;
            };
            if let Some(f) = decl.fields.iter().find(|f| f.name == tag) {
                let attrs = f.ty;
                return self.children_dynamic(attrs, field);
            }
            let fits =
                |(p, _): &&(String, TyId)| ast::key_pattern(p).is_some_and(|k| k.matches(tag));
            let by_pattern = decl.patterns.iter().find(fits).map(|(_, t)| *t);
            by_index = by_pattern.or(by_index).or(decl.rest);
        }
        by_index.is_some_and(|attrs| self.children_dynamic(attrs, field))
    }

    /// Does attributes type `attrs` take `children` (`field`) as a dynamic type: `attrs` itself
    /// dynamic, or its `children` field or index signature?
    fn children_dynamic(&mut self, attrs: TyId, field: &str) -> bool {
        if self.is_dynamic(attrs) {
            return true;
        }
        let Some(decl) = self.declared_of(attrs, String::new()) else {
            return false;
        };
        let ty = (decl.fields.iter().find(|f| f.name == field)).map_or(decl.rest, |f| Some(f.ty));
        ty.is_some_and(|t| self.is_dynamic(t))
    }

    fn is_dynamic(&mut self, t: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        self.cx.dynamic(core).is_some()
    }

    /// The attributes of precompiled host element `el` of automatic runtime `p`, each checked
    /// against `JSX.IntrinsicElements[tag]` as the generic lowering checks them; `None` once an
    /// unknown tag was reported.
    pub(super) fn automatic_template_attrs(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        tag: &str,
        tag_span: velt_common::Span,
    ) -> Option<Vec<Attr>> {
        let a = p.automatic.as_ref()?;
        self.void_children(p, el, tag);
        let mut decl = self.tag_props(a, tag, tag_span)?;
        let mut out = vec![];
        let mut given = vec![];
        for at in &el.attrs {
            let ast::JsxAttr::Named { name, value, span } = at else {
                continue;
            };
            let (n, name_span) = attr_name(name);
            if given.iter().any(|(g, _)| *g == n) {
                self.cx.err(
                    "JSX elements cannot have multiple attributes with the same name.",
                    name_span,
                );
            }
            let i = decl.fields.iter().position(|d| d.name == n);
            // As in `tsc`, a name with a hyphen is not held to an index signature.
            let i = i.or_else(|| match n.contains('-') {
                true => None,
                false => decl.pattern_field(&n),
            });
            let exp = match i {
                Some(i) => {
                    if let Some((d, index)) = decl.fields[i].at {
                        self.cx.rec_ref(name_span, Target::Field(d, index));
                    }
                    decl.fields[i].ty
                }
                // As in `tsc`, only a name with a hyphen may be undeclared.
                None if n.contains('-') => p.attr_value,
                None => match decl.rest {
                    Some(t) => t,
                    None => {
                        let names: Vec<String> =
                            decl.fields.iter().map(|d| d.name.clone()).collect();
                        self.no_property(&n, &decl.shown, &names, name_span, None);
                        self.attr_value(p, value, None, *span);
                        continue;
                    }
                },
            };
            let (h, _) = self.attr_value(p, value, Some(exp), *span);
            given.push((n.clone(), h.ty));
            out.push(Attr::dynamic(n, h));
        }
        if !real_children(&el.children).is_empty() {
            given.push((p.children_field.clone(), p.child));
        }
        let name_span = el.name.as_ref().map_or(el.span, |n| n.span());
        self.missing_declared(&decl, &given, name_span);
        Some(out)
    }
}
