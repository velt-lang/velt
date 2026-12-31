//! JSX written straight to the provider's output (docs/internals/contracts/jsx.md "Writing to the
//! output"). A runtime with the precompile exports may also export a type `Out` and
//!
//! ```ts ignore
//! function jsxBuilder(out: Out): StringBuilder;                 // where its markup goes
//! function jsxWriteText(out: Out, text: string): void;          // a text, escaped
//! function jsxWriteAttr(out: Out, name: string, value: AttrValue): void;
//! function jsxWriteChild(out: Out, child: Child): void;         // any other child
//! function jsxWritten(write: (out: Out) => void): Element;      // writing as a value
//! ```
//!
//! A function *writes* when its last parameter is an `Out` and it returns `void`: an arrow where
//! such a function type is expected (its hidden parameter is added when the arrow doesn't name
//! one), and a declared component's second body ([`crate::collect::jsx_written`]). What it returns
//! is then written to that output, in source order, and nothing is returned:
//! - an intrinsic element's markup, its dynamic texts and attributes in place, a template literal
//!   in an attribute piece by piece;
//! - a component element whose component writes: a call with the output;
//! - `c ? a : b`, `c && a`: an `if`; `xs.map((x) => <…/>)` of an array and
//!   `Array.from({ length: n }, (_, i) => <…/>)`: a loop;
//! - anything else is a value, as ever, and goes to `jsxWriteChild`.

use velt_common::Span;
use velt_syntax::ast;

use super::attrs::{attr_name, Fixed};
use super::children::{child_span, real_children};
use super::component::{synthetic, Component, ComponentFn};
use super::escape::escape_html;
use super::intrinsic_tag;
use super::precompile::precompilable;
use super::props::ElementProps;
use super::provider::{function, Provider};
use crate::body::recheck::Mark;
use crate::body::{FnCx, LocalKind, Want};
use crate::collect::jsx_written::{written_name, OUT_PARAM};
use crate::ctx::{Ctx, Item};
use crate::defs::FnKind;
use crate::hir::{self, DefId, ExprKind as H, StmtKind as S, TyId, TyKind};

/// The writing exports of a runtime: all of them, or none is used.
#[derive(Clone, Copy)]
pub(crate) struct Writer {
    out: TyId,
    builder: DefId,
    text: DefId,
    attr: DefId,
    child: DefId,
    written: DefId,
}

/// The exports of runtime module `t`.
pub(super) fn writer(cx: &mut Ctx, t: usize) -> Option<Writer> {
    let written = function(cx, t, "jsxWritten")?;
    let builder = function(cx, t, "jsxBuilder")?;
    Some(Writer {
        out: cx.fn_info(builder).params.first()?.ty,
        builder,
        text: function(cx, t, "jsxWriteText")?,
        attr: function(cx, t, "jsxWriteAttr")?,
        child: function(cx, t, "jsxWriteChild")?,
        written,
    })
}

/// Statements being made, with the static markup not yet written.
struct Writing<'p> {
    p: &'p Provider,
    w: Writer,
    out: String,
    html: String,
    stmts: Vec<hir::Stmt>,
}

impl<'m> FnCx<'_, 'm> {
    /// Arrow `e` as one that writes, where function type `exp` is expected: the name of its
    /// output, and the arrow with that parameter added when it doesn't declare it.
    pub(in crate::body::expr) fn writing_arrow(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
    ) -> Option<(String, Option<ast::Expr>)> {
        self.cx.modules[self.module].jsx_runtime.as_ref()?;
        // An optional one too (`error?: (message: string, out: Out) => void`), and a union's.
        let exp = self.cx.ty.opt_payload(exp?).unwrap_or(exp?);
        let types = self.cx.union_members(exp).unwrap_or_else(|| vec![exp]);
        let unit = self.cx.ty.unit;
        let (params, last) = types.into_iter().find_map(|t| match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, ret, .. } if *ret == unit => {
                Some((params.clone(), *params.last()?))
            }
            _ => None,
        })?;
        let ast::ExprKind::Arrow {
            params: written,
            ret: None,
            is_async: false,
            ..
        } = &e.kind
        else {
            return None;
        };
        let w = self.jsx_provider(e.span)?.writer?;
        if last != w.out {
            return None;
        }
        if written.len() == params.len() {
            let p = written.last()?;
            return p.pattern.is_none().then(|| (p.name.name.clone(), None));
        }
        let mut e = e.clone();
        let ast::ExprKind::Arrow {
            params: written, ..
        } = &mut e.kind
        else {
            return None;
        };
        let mut all = written.to_vec();
        let span = Span::new(e.span.file, e.span.lo, e.span.lo);
        for k in all.len()..params.len() {
            let name = match k + 1 == params.len() {
                true => OUT_PARAM.to_string(),
                false => format!("#unused{k}"),
            };
            all.push(ast::ArrowParam {
                name: ast::Ident { name, span },
                pattern: None,
                ty: None,
                default: None,
                optional: false,
                rest: false,
            });
        }
        *written = all.into();
        Some((OUT_PARAM.to_string(), Some(e)))
    }

    /// What a function that writes returns, written: `e` as one statement; `None` when this
    /// function doesn't write.
    pub(crate) fn written_result(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        // A component's second body has it as a parameter of its own.
        let own = |f: &crate::body::Frame| f.scopes.first()?.names.get(OUT_PARAM).copied();
        let out =
            (self.f.jsx_out.clone()).or_else(|| own(&self.f).map(|_| OUT_PARAM.to_string()))?;
        let p = self.jsx_provider(e.span)?;
        let w = p.writer?;
        let mut t = Writing {
            p: &p,
            w,
            out,
            html: String::new(),
            stmts: vec![],
        };
        self.write_value(&mut t, e);
        self.write_markup(&mut t, e.span);
        let unit = self.unit_expr(e.span);
        Some(self.with_lets(t.stmts, unit))
    }

    /// A component element used as a value whose component only writes: `jsxWritten((out) =>
    /// <C …/>)`.
    pub(super) fn written_as_value(
        &mut self,
        p: &Provider,
        el: &ast::JsxElement,
    ) -> Option<hir::Expr> {
        let w = p.writer?;
        let name = el.name.as_ref()?;
        if p.component_attrs.is_some() || intrinsic_tag(name).is_some() {
            return None;
        }
        let d = self.writing_def(&w, name)?;
        // Its own body returns an element: that one is used for a value. (`const Row =
        // component(…)` has none, and reading the constant would reach module state.)
        let own = self.named_fn(&super::component::callee_ast(name)).is_some();
        if own && self.cx.fn_info(d).name.ends_with(')') {
            return None;
        }
        let ty = self.cx.fn_info(w.written).params.first()?.ty;
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(synthetic(
                ast::ExprKind::Jsx(Box::new(el.clone())),
                el.span,
            ))),
            is_async: false,
        };
        let h = self.closure(&synthetic(arrow, el.span), Some(ty), true);
        Some(self.jsx_call(p, w.written, "jsxWritten", vec![h], el.span))
    }

    /// The function that writes component `name`: the function itself when it takes the output,
    /// else its second body.
    fn writing_def(&mut self, w: &Writer, name: &ast::JsxName) -> Option<DefId> {
        let callee = super::component::callee_ast(name);
        let Some((d, _)) = self.named_fn(&callee) else {
            // `const Row = component(…)`.
            let ast::JsxName::Ident(id) = name else {
                return None;
            };
            if self.is_local_name(&id.name) {
                return None;
            }
            let Item::Def(d) = self.cx.lookup_item_at(self.module, &id.name, id.span)? else {
                return None;
            };
            let (m, simple) = self.cx.global(d).map(|g| (g.module, g.name.clone()))?;
            let simple = simple.rsplit("::").next()?;
            return match self.cx.scopes[m].items.get(&written_name(simple))? {
                Item::Def(d) => Some(*d),
                _ => None,
            };
        };
        let f = self.cx.fn_info(d);
        if f.is_async {
            return None;
        }
        if f.params.len() == 2 && f.params[1].ty == w.out && f.ret == self.cx.ty.unit {
            return Some(d);
        }
        let (m, simple) = (f.module, f.name.rsplit("::").next()?.to_string());
        match self.cx.scopes[m].items.get(&written_name(&simple))? {
            Item::Def(d) if self.cx.try_fn(*d).is_some_and(|f| f.kind == FnKind::Free) => Some(*d),
            _ => None,
        }
    }

    fn write_value(&mut self, t: &mut Writing<'_>, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::Paren(x) => self.write_value(t, x),
            ast::ExprKind::Jsx(el) => self.write_element(t, el),
            ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Bool(_)) => {}
            ast::ExprKind::Lit(ast::Lit::Str(s)) => self.write_text(t, s, e.span),
            ast::ExprKind::Cond { cond, then, els } => {
                self.write_if(t, cond, then, Some(els), e.span)
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::And,
                lhs,
                rhs,
            } if holds_jsx(rhs) => {
                // Only a condition: `n && <b/>` shows the 0.
                match self.probe(lhs) == Some(self.cx.ty.bool_) {
                    true => self.write_if(t, lhs, rhs, None, e.span),
                    false => self.write_other(t, e),
                }
            }
            _ => {
                if !self.write_list(t, e) {
                    self.write_other(t, e);
                }
            }
        }
    }

    /// Any other expression: a text, or a value for `jsxWriteChild`. One that gives nothing (a
    /// call that wrote) is only run.
    fn write_other(&mut self, t: &mut Writing<'_>, e: &ast::Expr) {
        let h = self.expr(e, Some(t.p.child), Want::Move);
        self.write_hir(t, h);
    }

    fn write_hir(&mut self, t: &mut Writing<'_>, mut h: hir::Expr) {
        let span = h.span;
        if h.ty == self.cx.ty.str_ {
            if let H::Lit(hir::Lit::Str(s)) = &h.kind {
                let s = s.to_string();
                return self.write_text(t, &s, span);
            }
            // Read where it is: a text of shared data is not counted.
            if crate::body::places::is_place(&h) {
                crate::body::places::set_place_mode(&mut h, hir::UseMode::Borrow);
            }
            return self.write_call(t, t.w.text, "jsxWriteText", vec![h], span);
        }
        if self.is_number(h.ty) {
            self.write_markup(t, span);
            let method = match h.ty == self.cx.ty.i64 {
                true => "appendInt",
                false => "appendNumber",
            };
            let name = ast::Ident {
                name: format!("#number{}", span.lo),
                span,
            };
            let l = self.declare_local_mut(&name, h.ty, LocalKind::Let, false);
            let read = S::Let {
                local: l,
                init: Some(h),
            };
            t.stmts.push(stmt(read, span));
            return self.write_built(t, method, ident(&name.name, span), span);
        }
        if h.ty == self.cx.ty.unit {
            self.write_markup(t, span);
            t.stmts.push(stmt(S::Expr(h), span));
            return;
        }
        // A value of the program's (`{props.children}`) is only read.
        if crate::body::places::is_place(&h) {
            crate::body::places::set_place_mode(&mut h, hir::UseMode::Borrow);
        }
        let h = self.as_child(t.p, h);
        self.write_call(t, t.w.child, "jsxWriteChild", vec![h], span);
    }

    /// Text known at compile time; one with a `'` is the provider's to escape (`&#39;`, `&#x27;`).
    fn write_text(&mut self, t: &mut Writing<'_>, s: &str, span: Span) {
        if !s.contains('\'') {
            return t.html.push_str(&escape_html(s));
        }
        let h = self.str_lit(s, span);
        self.write_call(t, t.w.text, "jsxWriteText", vec![h], span);
    }

    /// `name(out, …args)`, after the markup before it.
    fn write_call(
        &mut self,
        t: &mut Writing<'_>,
        d: DefId,
        name: &str,
        mut args: Vec<hir::Expr>,
        span: Span,
    ) {
        self.write_markup(t, span);
        args.insert(0, self.output(t, span));
        let call = self.jsx_call(t.p, d, name, args, span);
        t.stmts.push(stmt(S::Expr(call), span));
    }

    fn output(&mut self, t: &Writing<'_>, span: Span) -> hir::Expr {
        self.expr(&ident(&t.out, span), Some(t.w.out), Want::Borrow)
    }

    fn write_markup(&mut self, t: &mut Writing<'_>, span: Span) {
        if t.html.is_empty() {
            return;
        }
        let html = std::mem::take(&mut t.html);
        let html = super::attrs::str_lit_ast(&html, span);
        self.write_built(t, "append", html, span);
    }

    /// `jsxBuilder(out).method(e)`: a literal is appended in place, a number as its digits.
    fn write_built(&mut self, t: &mut Writing<'_>, method: &str, e: ast::Expr, span: Span) {
        let args = vec![self.output(t, span)];
        let builder = self.jsx_call(t.p, t.w.builder, "jsxBuilder", args, span);
        let method = ast::Ident {
            name: method.to_string(),
            span,
        };
        let call = self.method_call_on(builder, &method, &[], &[e], None, span);
        t.stmts.push(stmt(S::Expr(call), span));
    }

    /// Statements checked as source, their JSX statements written (`FnCx::expr_stmt`).
    fn write_stmt(&mut self, t: &mut Writing<'_>, s: ast::StmtKind, span: Span) {
        self.write_markup(t, span);
        self.stmts_into(&[ast::Stmt { kind: s, span }], &mut t.stmts);
    }

    fn write_if(
        &mut self,
        t: &mut Writing<'_>,
        c: &ast::Expr,
        a: &ast::Expr,
        b: Option<&ast::Expr>,
        span: Span,
    ) {
        let s = ast::StmtKind::If {
            cond: Box::new(c.clone()),
            then: shown(a),
            els: b.map(|b| {
                Box::new(ast::Stmt {
                    kind: ast::StmtKind::Block(shown(b)),
                    span: b.span,
                })
            }),
        };
        self.write_stmt(t, s, span);
    }

    fn write_element(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        // A key means nothing to an output: only what it calls is run, after the element.
        if let Some(k) = el.attrs.iter().position(super::key::is_key) {
            let mut el = el.clone();
            let key = el.attrs.remove(k);
            self.write_element(t, &el);
            if let ast::JsxAttr::Named {
                value: Some(ast::JsxAttrValue::Expr { expr, .. }),
                ..
            } = key
            {
                let h = self.expr(&expr, None, Want::Borrow);
                if !matches!(h.kind, H::Lit(_)) && !crate::body::places::is_place(&h) {
                    self.write_markup(t, h.span);
                    let span = h.span;
                    t.stmts.push(stmt(S::Expr(h), span));
                }
            }
            return;
        }
        let Some(name) = &el.name else {
            return self.write_children(t, el);
        };
        match intrinsic_tag(name) {
            Some(tag) if precompilable(t.p, el, &tag) => {
                self.write_intrinsic(t, el, &tag, name.span())
            }
            Some(_) => self.write_element_value(t, el),
            None => {
                if !self.write_component(t, el, name) {
                    self.write_element_value(t, el);
                }
            }
        }
    }

    fn write_element_value(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        let h = self.jsx_element(t.p, el);
        self.write_hir(t, h);
    }

    fn write_children(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        for c in real_children(&el.children) {
            match c {
                ast::JsxChild::Text { value, span } => self.write_text(t, value, *span),
                ast::JsxChild::Expr { expr: Some(e), .. } => self.write_value(t, e),
                ast::JsxChild::Element(el) => self.write_element(t, el),
                _ => {
                    let h = self.child_value(t.p, c, t.p.child);
                    let h = hir::Expr {
                        span: child_span(c),
                        ..h
                    };
                    self.write_hir(t, h);
                }
            }
        }
    }

    fn write_intrinsic(
        &mut self,
        t: &mut Writing<'_>,
        el: &ast::JsxElement,
        tag: &str,
        tag_span: Span,
    ) {
        // Template literals are written in pieces; an empty text is checked in their place.
        let mut el = el.clone();
        let mut pieces: Vec<(String, ast::Expr)> = vec![];
        for a in &mut el.attrs {
            let ast::JsxAttr::Named { name, value, .. } = a else {
                continue;
            };
            let Some(ast::JsxAttrValue::Expr { expr, .. }) = value else {
                continue;
            };
            if matches!(expr.kind, ast::ExprKind::Template { .. }) {
                let (n, _) = attr_name(name);
                let empty = super::attrs::str_lit_ast("", expr.span);
                let whole = std::mem::replace(expr, empty);
                pieces.push((n, whole));
            }
        }
        let (mut lets, mut open) = (vec![], super::open_spread::Open::default());
        let Some(attrs) = self.intrinsic_attrs(t.p, &el, tag, tag_span, (&mut lets, &mut open))
        else {
            return self.jsx_loose(t.p, &el);
        };
        t.html.push('<');
        t.html.push_str(tag);
        for a in attrs {
            if let Some((_, whole)) = pieces.iter().find(|p| p.0 == a.name) {
                t.html.push_str(&format!(" {}=\"", a.name));
                self.write_template(t, whole);
                t.html.push('"');
                continue;
            }
            match (a.fixed, a.text) {
                (Some(Fixed::Text(s)), _) => {
                    t.html.push_str(&format!(" {}=\"", a.name));
                    self.write_text(t, &s, a.value.span);
                    t.html.push('"');
                }
                (Some(Fixed::Bare), _) => t.html.push_str(&format!(" {}", a.name)),
                (None, Some(s)) => {
                    t.html.push_str(&format!(" {}=\"", a.name));
                    self.write_hir(t, s);
                    t.html.push('"');
                }
                (None, None) => {
                    let span = a.value.span;
                    let name = self.str_lit(&a.name, span);
                    self.write_call(t, t.w.attr, "jsxWriteAttr", vec![name, a.value], span);
                }
            }
        }
        t.html.push('>');
        if !t.p.is_void(tag) {
            self.write_children(t, &el);
            t.html.push_str(&format!("</{tag}>"));
        }
    }

    /// The pieces of template literal `e`, in order.
    fn write_template(&mut self, t: &mut Writing<'_>, e: &ast::Expr) {
        let ast::ExprKind::Template { quasis, exprs } = &e.kind else {
            return;
        };
        for (i, q) in quasis.iter().enumerate() {
            self.write_text(t, q, e.span);
            let Some(x) = exprs.get(i) else { continue };
            let ty = self.probe(x);
            if ty == Some(self.cx.ty.str_) || ty.is_some_and(|ty| self.is_number(ty)) {
                self.write_other(t, x);
            } else {
                // As JavaScript writes any other value in a text.
                let one = ast::ExprKind::Template {
                    quasis: vec![String::new(), String::new()],
                    exprs: vec![x.clone()],
                };
                self.write_other(t, &synthetic(one, x.span));
            }
        }
    }

    fn is_number(&self, ty: TyId) -> bool {
        ty == self.cx.ty.f64 || ty == self.cx.ty.i64
    }

    /// `<C …/>` of a component that writes: `C(props, out)`.
    fn write_component(
        &mut self,
        t: &mut Writing<'_>,
        el: &ast::JsxElement,
        name: &ast::JsxName,
    ) -> bool {
        if t.p.component_attrs.is_some() {
            return false;
        }
        let Some(d) = self.writing_def(&t.w, name) else {
            return false;
        };
        let callee = super::component::callee_ast(name);
        let span = el.span;
        let c = self.fn_callable(d, String::new(), callee.span);
        let props = match c.params.len() {
            2 => c.params[0].ty,
            _ => self.cx.anon_type(&[], self.module),
        };
        let takes_props = c.params.len() == 2;
        let tag = name.to_source();
        let c = Component {
            func: ComponentFn::Named {
                callee,
                takes_props,
            },
            props,
            ret: c.ret,
            type_params: super::component::TypeParams {
                names: c.slot_names,
                defaults: c.defaults,
            },
            is_async: false,
            identity: String::new(),
        };
        let mut lets = vec![];
        let Some(ElementProps { props, .. }) = self.component_props(t.p, el, &c, &tag, &mut lets)
        else {
            self.jsx_loose(t.p, el);
            return true;
        };
        self.write_markup(t, span);
        t.stmts.extend(lets);
        let out = self.output(t, span);
        let args = match takes_props {
            true => vec![props, out],
            false => vec![out],
        };
        let call = self.jsx_call(t.p, d, &tag, args, span);
        t.stmts.push(stmt(S::Expr(call), span));
        true
    }

    /// `xs.map((x) => <…/>)` of an array, `Array.from({ length: n }, (_, i) => <…/>)`: a loop.
    fn write_list(&mut self, t: &mut Writing<'_>, e: &ast::Expr) -> bool {
        let ast::ExprKind::Call {
            callee,
            args,
            optional: false,
            type_args,
        } = &e.kind
        else {
            return false;
        };
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return false;
        };
        let Some(ast::ExprKind::Arrow {
            params,
            ret: None,
            is_async: false,
            body: ast::ArrowBody::Expr(row),
            ..
        }) = args.last().map(|a| &a.kind)
        else {
            return false;
        };
        let simple = params
            .iter()
            .all(|p| p.ty.is_none() && p.default.is_none() && !p.rest && !p.optional);
        if !type_args.is_empty() || !simple || !holds_jsx(row) || params.len() > 2 {
            return false;
        }
        let span = e.span;
        let bind = |p: &ast::ArrowParam| match &p.pattern {
            Some(p) => (**p).clone(),
            None => pattern(&p.name),
        };
        match (prop.name.as_str(), args.as_slice()) {
            ("map", [_]) if params.len() == 1 => {
                let array = self
                    .probe(object)
                    .is_some_and(|ty| matches!(self.cx.ty.kind(ty), TyKind::Array(_)));
                if !array {
                    return false;
                }
                let s = ast::StmtKind::ForOf {
                    kind: ast::VarKind::Const,
                    pattern: Box::new(bind(&params[0])),
                    iter: object.clone(),
                    body: shown(row),
                    is_await: false,
                };
                self.write_stmt(t, s, span);
                true
            }
            ("from", [source, _]) => {
                let of_array = matches!(&object.kind, ast::ExprKind::Ident(a) if a.name == "Array")
                    && !self.is_local_name("Array");
                let Some(n) = length_only(source).filter(|_| of_array) else {
                    return false;
                };
                // The first parameter is `undefined` for each: only a loop when nobody reads it.
                if params.first().is_some_and(|p| p.name.name != "_") {
                    return false;
                }
                let i = params
                    .get(1)
                    .map_or_else(|| "#i".to_string(), |p| p.name.name.clone());
                let at = Span::new(span.file, span.lo, span.lo);
                let (i, len) = (ident(&i, at), ident("#n", at));
                let zero = synthetic(ast::ExprKind::Lit(int(0)), at);
                let var = |kind, name: &ast::Expr, init: ast::Expr| {
                    let ast::ExprKind::Ident(id) = &name.kind else {
                        unreachable!("ICE: a loop's name")
                    };
                    ast::StmtKind::Var(Box::new(ast::VarDecl {
                        kind,
                        pattern: pattern(id),
                        ty: Some(Box::new(number(at))),
                        init: Some(init),
                        span: at,
                        c_const: false,
                        c_global: None,
                    }))
                };
                let test = ast::ExprKind::Binary {
                    op: ast::BinaryOp::Lt,
                    lhs: Box::new(i.clone()),
                    rhs: Box::new(len.clone()),
                };
                let next = ast::ExprKind::Assign {
                    op: Some(ast::BinaryOp::Add),
                    target: Box::new(i.clone()),
                    value: Box::new(synthetic(ast::ExprKind::Lit(int(1)), at)),
                };
                let mut body = shown(row);
                body.stmts.push(ast::Stmt {
                    kind: ast::StmtKind::Expr(synthetic(next, at)),
                    span: at,
                });
                let stmts = vec![
                    var(ast::VarKind::Const, &len, n.clone()),
                    var(ast::VarKind::Let, &i, zero),
                    ast::StmtKind::While {
                        cond: Box::new(synthetic(test, at)),
                        body,
                    },
                ];
                let stmts = stmts
                    .into_iter()
                    .map(|kind| ast::Stmt { kind, span: at })
                    .collect();
                self.write_stmt(t, ast::StmtKind::Block(ast::Block { stmts, span }), span);
                true
            }
            _ => false,
        }
    }

    /// The type of `e`, checked for that alone.
    fn probe(&mut self, e: &ast::Expr) -> Option<TyId> {
        let mark = Mark::here(self.cx);
        let frames = (
            self.f.clone(),
            self.outer.clone(),
            self.refused_reads.clone(),
            self.literal.clone(),
        );
        let h = self.expr(e, None, Want::Borrow);
        let ok = !mark.own_failed(self.cx);
        mark.rollback(self.cx);
        (self.f, self.outer, self.refused_reads, self.literal) = frames;
        ok.then_some(h.ty)
    }
}

/// `{ e }`, whose JSX [`FnCx::expr_stmt`] writes: `e` as the child of a fragment.
fn shown(e: &ast::Expr) -> ast::Block {
    let el = ast::JsxElement {
        name: None,
        type_args: vec![],
        attrs: vec![],
        children: vec![ast::JsxChild::Expr {
            expr: Some(e.clone()),
            span: e.span,
        }],
        closing_name: None,
        span: e.span,
    };
    ast::Block {
        stmts: vec![ast::Stmt {
            kind: ast::StmtKind::Expr(synthetic(ast::ExprKind::Jsx(Box::new(el)), e.span)),
            span: e.span,
        }],
        span: e.span,
    }
}

/// Does `e` give JSX itself (not only in a function inside it)?
pub(crate) fn holds_jsx(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Jsx(_) => true,
        ast::ExprKind::Paren(x) => holds_jsx(x),
        ast::ExprKind::Cond { then, els, .. } => holds_jsx(then) || holds_jsx(els),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::And,
            rhs,
            ..
        } => holds_jsx(rhs),
        _ => false,
    }
}

/// `n` of `{ length: n }`.
fn length_only(e: &ast::Expr) -> Option<&ast::Expr> {
    match &e.kind {
        ast::ExprKind::Object(props) => match props.as_slice() {
            [ast::ObjectProp::KeyValue(k, n)] if k.name == "length" => Some(n),
            _ => None,
        },
        _ => None,
    }
}

fn int(value: u64) -> ast::Lit {
    ast::Lit::Int {
        value: velt_common::U128::from(u128::from(value)),
        suffix: None,
    }
}

fn stmt(kind: S, span: Span) -> hir::Stmt {
    hir::Stmt { kind, span }
}

fn ident(name: &str, span: Span) -> ast::Expr {
    synthetic(
        ast::ExprKind::Ident(ast::Ident {
            name: name.to_string(),
            span,
        }),
        span,
    )
}

fn pattern(name: &ast::Ident) -> ast::Pattern {
    ast::Pattern {
        id: ast::NodeId(u32::MAX),
        kind: ast::PatternKind::Ident(name.clone()),
        span: name.span,
    }
}

fn number(span: Span) -> ast::TypeExpr {
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![ast::Ident {
                name: "number".to_string(),
                span,
            }],
            args: vec![],
        },
        span,
    }
}
