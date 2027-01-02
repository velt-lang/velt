//! Attributes of intrinsic elements: each is checked against the tag's field of
//! `JSX.IntrinsicElements` (unknown names are errors, except those with `-` or `:`, and every
//! attribute of a custom element `<my-tag>` goes unchecked), then converted to `JSX.AttrValue`. Spread sources
//! `{...obj}` contribute their fields; a later attribute overrides an earlier spread field in place.

use velt_common::Span;
use velt_syntax::ast;

use super::key::is_key;
use super::open_spread::Open;
use super::props::is_constant;
use super::provider::Provider;
use crate::body::{FnCx, Want};
use crate::hir::{self, DefId, ExprKind as H, FloatTy, TyId, TyKind};
use crate::ide::record::Target;

/// An intrinsic attribute as the runtime receives it.
pub(super) struct Attr {
    pub name: String,
    /// The value converted to `JSX.AttrValue`.
    pub value: hir::Expr,
    /// The value as a `string`, `number`, `boolean` or function, for a runtime that takes one of any type
    /// (`Writer::any_value`); `None` for any other value, which it gets as `JSX.AttrValue`.
    pub own: Option<hir::Expr>,
    /// The value when it is known at compile time (the precompile lowering writes it out).
    pub fixed: Option<Fixed>,
    /// Written as `name=…` (not taken from a spread source).
    explicit: bool,
    /// The value's own type (for messages).
    written: TyId,
    /// The value and the type declared for it, still to be checked and converted to [`Attr::value`]: a
    /// spread's, while a later one may replace it.
    unchecked: Option<(hir::Expr, Option<TyId>)>,
}

impl Attr {
    /// Attribute `name` written as `name={…}`, with its checked value (no compile-time value: the
    /// runtime writes it, `jsxAttr`).
    pub(super) fn dynamic(name: String, value: hir::Expr) -> Attr {
        let written = value.ty;
        Attr {
            name,
            value,
            own: None,
            fixed: None,
            explicit: true,
            written,
            unchecked: None,
        }
    }
}

/// A compile-time attribute value.
pub(super) enum Fixed {
    /// `name="text"` (entities already decoded).
    Text(String),
    /// A bare `name` (`true`).
    Bare,
}

/// The attribute object type of a checked tag: its fields, and its name for messages.
struct TagAttrs {
    def: DefId,
    fields: Vec<(String, TyId)>,
    shown: String,
}

impl FnCx<'_, '_> {
    /// The attributes of intrinsic element `el` (tag `tag`), spread sources bound in `lets`, and
    /// those that may give other names noted in `open`;
    /// `None` if the tag is not in `JSX.IntrinsicElements` (reported).
    pub(super) fn intrinsic_attrs(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
        tag: &str,
        tag_span: Span,
        (lets, open): (&mut Vec<hir::Stmt>, &mut Open),
    ) -> Option<Vec<Attr>> {
        let tag_attrs = self.tag_attrs(p, tag, tag_span).ok()?;
        let children = (tag_attrs.iter())
            .flat_map(|t| &t.fields)
            .find(|(n, _)| *n == p.children_field)
            .map(|(_, ty)| *ty);
        if let Some(ty) = children {
            self.tag_children(p, el, tag, ty);
        }
        let mut out: Vec<Attr> = vec![];
        let mut spread = false;
        for (i, a) in el.attrs.iter().enumerate() {
            match a {
                // `createElement(tag, { ...o, key })`: after a spread the key has its place.
                _ if is_key(a) => {
                    if spread {
                        self.bind_attrs(&mut out, lets);
                        let key = self.jsx_key(p, el);
                        open.key = Some(self.temp("<key>", key, lets));
                    }
                }
                ast::JsxAttr::Spread { expr, span } => {
                    spread = true;
                    self.bind_attrs(&mut out, lets);
                    let fields = self.spread_fields(expr, None, lets, true);
                    self.hold_sources(lets);
                    let names = fields.iter().map(|f| f.0.clone()).collect();
                    self.open_spread(names, open, lets);
                    let rest = &el.attrs[i + 1..];
                    let last = !rest
                        .iter()
                        .any(|a| matches!(a, ast::JsxAttr::Spread { .. }));
                    for (name, h, src) in fields {
                        let Ok(fty) = self.attr_field(p, tag_attrs.as_ref(), &name, *span) else {
                            continue;
                        };
                        let mut attr = Attr {
                            value: self.mk(H::Lit(hir::Lit::Bool(true)), self.cx.ty.bool_, *span),
                            own: None,
                            fixed: None,
                            explicit: false,
                            written: h.ty,
                            unchecked: None,
                            name,
                        };
                        // One that a later attribute replaces only holds its place: as in `tsc`, its value isn't
                        // checked.
                        if !is_written(rest, &attr.name) {
                            attr.unchecked = Some((h, fty));
                        }
                        // One the source may lack leaves the earlier value where it does.
                        let earlier = out.iter().position(|a| a.name == attr.name);
                        if let (Some(at), true) = (earlier, attr.unchecked.is_some()) {
                            let there = src.given.clone();
                            if let Some(there) = there.or_else(|| self.source_guard(&src, *span)) {
                                let none = self.unit_expr(*span);
                                self.check_attr(p, &mut out[at], tag);
                                self.check_attr(p, &mut attr, tag);
                                let before = std::mem::replace(&mut out[at].value, none);
                                attr.value = self.spread_if(there, attr.value, before, *span);
                            }
                        }
                        // (Before a later spread: whether that replaces it is seen there.)
                        if last {
                            self.check_attr(p, &mut attr, tag);
                        }
                        add(&mut out, self, attr, *span);
                    }
                }
                ast::JsxAttr::Named { name, value, span } => {
                    let (n, name_span) = attr_name(name);
                    open.written([n.clone()]);
                    let Ok(fty) = self.attr_field(p, tag_attrs.as_ref(), &n, name_span) else {
                        self.attr_value(p, value, None, *span);
                        continue;
                    };
                    let exp = fty.unwrap_or(p.attr_value);
                    let (h, fixed) = self.attr_value(p, value, Some(exp), *span);
                    let written = h.ty;
                    let own = (p.writer.filter(|w| w.any_value())).and_then(|_| self.own_value(&h));
                    let value = self.attr_converted(p, h, fty, &n, tag);
                    let attr = Attr {
                        name: n,
                        value,
                        own,
                        fixed,
                        explicit: true,
                        written,
                        unchecked: None,
                    };
                    add(&mut out, self, attr, name_span);
                }
            }
        }
        for attr in &mut out {
            self.check_attr(p, attr, tag);
        }
        if let Some(t) = &tag_attrs {
            let children = !super::children::real_children(&el.children).is_empty();
            let children = children.then_some(p.children_field.as_str());
            self.missing_attrs(t, &out, children, tag_span);
        }
        Some(out)
    }

    /// Checks and converts the value of `attr`, if that is still to be done ([`Attr::unchecked`]).
    fn check_attr(&mut self, p: &Provider, attr: &mut Attr, tag: &str) {
        if let Some((h, fty)) = attr.unchecked.take() {
            attr.value = self.attr_converted(p, h, fty, &attr.name, tag);
        }
    }

    /// Evaluates the attributes so far, before what `lets` gets next (a spread source, a key).
    fn bind_attrs(&mut self, out: &mut [Attr], lets: &mut Vec<hir::Stmt>) {
        for a in out.iter_mut().filter(|a| a.fixed.is_none()) {
            if a.explicit && !is_constant(&a.value) {
                let none = self.unit_expr(a.value.span);
                let value = std::mem::replace(&mut a.value, none);
                a.value = self.temp("<attr>", value, lets);
            }
        }
    }

    /// TS2741 for every attribute the tag requires (a field that is not `T | null`) but `el`
    /// does not give; `children`: the one its children are, if it has some.
    fn missing_attrs(
        &mut self,
        tag: &TagAttrs,
        given: &[Attr],
        children: Option<&str>,
        span: Span,
    ) {
        for (name, ty) in &tag.fields {
            if children == Some(name.as_str()) {
                continue;
            }
            if self.cx.ty.opt_payload(*ty).is_some() || given.iter().any(|a| a.name == *name) {
                continue;
            }
            let given: Vec<String> = given
                .iter()
                .map(|a| format!("{}: {}", a.name, self.cx.display(a.written)))
                .collect();
            let given = if given.is_empty() {
                "{}".to_string()
            } else {
                format!("{{ {} }}", given.join("; "))
            };
            self.cx.err(
                format!(
                    "Property '{name}' is missing in type '{given}' but required in type '{}'.",
                    tag.shown
                ),
                span,
            );
        }
    }

    /// `JSX.IntrinsicElements[tag]`; `Ok(None)` for tags whose attributes are not checked
    /// (custom elements, namespaced tags).
    fn tag_attrs(&mut self, p: &Provider, tag: &str, span: Span) -> Result<Option<TagAttrs>, ()> {
        if tag.contains('-') || tag.contains(':') {
            return Ok(None);
        }
        let Some((d, tags)) = self.attr_fields(p.intrinsics) else {
            self.cx.err(
                format!(
                    "`JSX.IntrinsicElements` of the JSX provider '{}' must be an object type",
                    p.source
                ),
                span,
            );
            return Err(());
        };
        let Some(i) = tags.iter().position(|(n, _)| n == tag) else {
            let names: Vec<String> = tags.into_iter().map(|(n, _)| n).collect();
            self.no_property(tag, "JSX.IntrinsicElements", &names, span, None);
            return Err(());
        };
        self.cx.rec_ref(span, Target::Field(d, i as u32));
        let Some((def, fields)) = self.attr_fields(tags[i].1) else {
            self.cx.err(
                format!("`JSX.IntrinsicElements[\"{tag}\"]` must be an object type of attributes"),
                span,
            );
            return Err(());
        };
        let shown = format!("JSX.IntrinsicElements[\"{tag}\"]");
        Ok(Some(TagAttrs { def, fields, shown }))
    }

    /// The fields (name, type) of object type `t` (an anonymous object type or a struct).
    pub(in crate::body::expr) fn object_fields(
        &mut self,
        t: TyId,
    ) -> Option<(DefId, Vec<(String, TyId)>)> {
        let (d, args) = self.adt_of(t)?;
        if self.is_class_def(d) {
            return None;
        }
        let fields: Vec<(String, TyId)> = self
            .cx
            .adt(d)?
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty))
            .collect();
        let fields = fields
            .into_iter()
            .map(|(n, t)| (n, self.cx.subst(t, &args)))
            .collect();
        Some((d, fields))
    }

    /// The declared type of attribute `name` (`Ok(None)`: not checked); unknown names are
    /// reported.
    fn attr_field(
        &mut self,
        p: &Provider,
        tag: Option<&TagAttrs>,
        name: &str,
        span: Span,
    ) -> Result<Option<TyId>, ()> {
        let Some(tag) = tag else {
            return Ok(None);
        };
        if let Some(i) = tag.fields.iter().position(|(n, _)| n == name) {
            self.cx.rec_ref(span, Target::Field(tag.def, i as u32));
            return Ok(Some(tag.fields[i].1));
        }
        // As in `tsc`, a name with a hyphen that the type doesn't give is not held to an index signature.
        if name.contains('-') || name.contains(':') {
            return Ok(None);
        }
        let pattern =
            |(n, _): &&(String, TyId)| ast::key_pattern(n).is_some_and(|k| k.matches(name));
        if let Some((_, ty)) = tag.fields.iter().find(pattern) {
            return Ok(Some(*ty));
        }
        let names: Vec<String> = tag.fields.iter().map(|(n, _)| n.clone()).collect();
        let note = is_event_handler(name).then(|| {
            format!(
                "the JSX provider '{}' declares no event handlers: server-rendered HTML cannot run them; attach them with a JSX provider that has client-side support",
                p.source
            )
        });
        self.no_property(name, &tag.shown, &names, span, note);
        Err(())
    }

    /// Value of attribute `value` checked against `exp` (when given), and its compile-time form.
    pub(super) fn attr_value(
        &mut self,
        p: &Provider,
        value: &Option<ast::JsxAttrValue>,
        exp: Option<TyId>,
        span: Span,
    ) -> (hir::Expr, Option<Fixed>) {
        match value {
            None => {
                // (`{ many: true }` takes `true` alone, which a `boolean` is not.)
                let exp = self.hint(exp).filter(|t| self.takes_true_alone(*t));
                let t = match exp {
                    Some(_) => {
                        let lit = ast::ExprKind::Lit(ast::Lit::Bool(true));
                        self.expr(&super::component::synthetic(lit, span), exp, Want::Move)
                    }
                    None => self.mk(H::Lit(hir::Lit::Bool(true)), self.cx.ty.bool_, span),
                };
                (t, Some(Fixed::Bare))
            }
            Some(ast::JsxAttrValue::Str { value, span }) => {
                let lit = str_lit_ast(value, *span);
                let h = self.expr(&lit, exp, Want::Move);
                (h, Some(Fixed::Text(value.clone())))
            }
            Some(ast::JsxAttrValue::Expr { expr, .. }) => (self.expr(expr, exp, Want::Move), None),
            Some(ast::JsxAttrValue::Element(el)) => (self.jsx_element(p, el), None),
        }
    }

    /// Is `t` the type of the literal `true`, or a union with it?
    fn takes_true_alone(&mut self, t: TyId) -> bool {
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        let mut literals = members.iter().filter_map(|m| self.cx.lit_value(*m));
        literals.any(|l| l == hir::LitValue::Bool(true))
    }

    /// Attribute value `h` by itself ([`Attr::own`]): one of a literal type, a union of them, an enum or
    /// another type of numbers is the `string`, `number` or `boolean` it is, so that a runtime that asks
    /// for these three misses none.
    fn own_value(&mut self, h: &hir::Expr) -> Option<hir::Expr> {
        if self.cx.dynamic(h.ty).is_some() {
            return None;
        }
        let h = self.enum_as_base(h.clone());
        let h = self.mixed_as_number(h);
        // (Its type is an `i64` where the attribute's is not `number`, but it is no such number.)
        let literal = self.cx.widened(h.ty) != h.ty;
        let mut h = self.widen_value(h);
        let (f64_, str_, bool_) = (self.cx.ty.f64, self.cx.ty.str_, self.cx.ty.bool_);
        let exact = match self.cx.ty.kind(h.ty) {
            // (A 64-bit one may be more than a `number` holds.)
            TyKind::Int(t) => literal || t.bits() <= 32,
            TyKind::Float(FloatTy::F32) => true,
            _ => false,
        };
        if literal && exact {
            // (No conversion of an `i64` by itself: only a literal's is known to fit.)
            let span = h.span;
            h = self.mk(H::Cast(Box::new(h)), f64_, span);
        } else if exact {
            h = self.try_coerce(h, f64_).ok()?;
        }
        let function = matches!(self.cx.ty.kind(h.ty), TyKind::FnPtr { .. });
        ([f64_, str_, bool_].contains(&h.ty) || function).then_some(h)
    }

    /// `h` converted to the attribute's declared type `fty` (if checked), then to
    /// `JSX.AttrValue`.
    fn attr_converted(
        &mut self,
        p: &Provider,
        h: hir::Expr,
        fty: Option<TyId>,
        name: &str,
        tag: &str,
    ) -> hir::Expr {
        let h = match fty {
            Some(t) => {
                let h = self.same_absence(h, t);
                self.jsx_coerce(h, t, &format!("in attribute '{name}' of <{tag}>"))
            }
            None => h,
        };
        let note = format!(
            "attribute values are passed to the JSX provider '{}' as `JSX.AttrValue`",
            p.source
        );
        self.attr_coerce(h, p.attr_value, &note)
    }

    /// `h` converted to `JSX.AttrValue` (`to`). An `undefined` value leaves the attribute out,
    /// as a `null` does: a provider whose `JSX.AttrValue` has only `null` gets that.
    pub(super) fn attr_coerce(&mut self, h: hir::Expr, to: TyId, note: &str) -> hir::Expr {
        // (`n?: number | null`: either leaves it out.)
        let both = self.is_three_state(h.ty) && !self.is_three_state(to);
        let h = match both && self.cx.ty.nothing_of(to).is_some() {
            true => self.undefined_as_null(h),
            false => h,
        };
        let h = self.same_absence(h, to);
        self.jsx_coerce(h, to, note)
    }

    /// `h` with the nothing `to` keeps, when `h` is a `T | null` and `to` a `T | undefined` or
    /// the reverse: an attribute is left out for either (`title={maybe}` with `maybe: string |
    /// null` for an optional `title?: string`).
    fn same_absence(&mut self, h: hir::Expr, to: TyId) -> hir::Expr {
        match (self.cx.ty.nothing_of(h.ty), self.cx.ty.nothing_of(to)) {
            (Some(hir::Nothing::Undefined), Some(hir::Nothing::Null)) => {
                self.with_nothing(h, hir::Nothing::Null)
            }
            (Some(hir::Nothing::Null), Some(hir::Nothing::Undefined)) => {
                self.with_nothing(h, hir::Nothing::Undefined)
            }
            _ => h,
        }
    }

    /// Is `t` a `T | undefined` (not also `null`)?
    pub(super) fn undefined_only(&self, t: TyId) -> bool {
        self.cx.ty.nothing_of(t) == Some(hir::Nothing::Undefined)
    }

    /// Is `t` a `T | null` (not also `undefined`)?
    pub(super) fn null_only(&self, t: TyId) -> bool {
        self.cx.ty.nothing_of(t) == Some(hir::Nothing::Null)
    }
}

/// Is an attribute `name` written among `attrs`? (A key is none.)
fn is_written(attrs: &[ast::JsxAttr], name: &str) -> bool {
    (attrs.iter().filter(|a| !is_key(a)))
        .any(|a| matches!(a, ast::JsxAttr::Named { name: n, .. } if attr_name(n).0 == name))
}

/// Record attribute `attr`; a later one replaces an earlier spread field of the same name in
/// place, two written ones with the same name are an error.
fn add(out: &mut Vec<Attr>, fx: &mut FnCx, attr: Attr, span: Span) {
    match out.iter_mut().find(|a| a.name == attr.name) {
        Some(prev) if prev.explicit && attr.explicit => fx.cx.err(
            "JSX elements cannot have multiple attributes with the same name.",
            span,
        ),
        Some(prev) => *prev = attr,
        None => out.push(attr),
    }
}

/// The written name of an attribute and the span to report it at.
pub(super) fn attr_name(name: &ast::JsxAttrName) -> (String, Span) {
    let span = match name {
        ast::JsxAttrName::Ident(id) => id.span,
        ast::JsxAttrName::Namespaced(ns, id) => ns.span.to(id.span),
    };
    (name.to_source(), span)
}

/// A string literal expression with the source span of the JSX text it comes from.
pub(super) fn str_lit_ast(value: &str, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Lit(ast::Lit::Str(value.to_string())),
        span,
    }
}

/// `onClick`, `onSubmit`, …: the shape of a DOM event handler attribute.
fn is_event_handler(name: &str) -> bool {
    name.strip_prefix("on")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_handler_names() {
        assert!(is_event_handler("onClick"));
        assert!(is_event_handler("onSubmit"));
        assert!(!is_event_handler("one"));
        assert!(!is_event_handler("on"));
        assert!(!is_event_handler("class"));
    }
}
