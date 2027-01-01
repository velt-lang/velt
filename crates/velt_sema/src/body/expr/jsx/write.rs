//! JSX written to an output (docs/internals/contracts/jsx.md "Writing to an output"): a runtime
//! that exports a type `Out` and the `jsxWrite…` functions gets the JSX a function gives back as
//! calls in source order, with no element made for it. [`super::write_fn`] says which functions
//! write, this file what an element becomes:
//! - `<a b={x}>{c}</a>`: its static parts as one `jsxWriteMarkup(out, "…")` where the runtime has
//!   that, else `jsxWriteOpen(out, "a")` and `jsxWriteClose(out, "a")` around the rest;
//!   `jsxWriteAttr(out, "b", x)`; a `string` child is `jsxWriteText(out, c)`;
//! - `<C … />` of a function that writes: a call with the output ([`super::write_call`]);
//! - `c ? a : b` and `c && a` (`c` a `boolean`): an `if`; `xs.map((x) => <…/>)` of an array:
//!   `xs.forEach`, whose function writes the row;
//! - anything else is a value, made as without these exports, and goes to `jsxWriteChild`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::attrs::Fixed;
use super::children::{child_span, real_children};
use super::component::synthetic;
use super::escape::escape_html;
use super::intrinsic_tag;
use super::key::is_key;
use super::precompile::precompilable;
use super::provider::{function, type_export, Provider};
use super::write_fn::{gives_jsx, OUT_PARAM};
use super::write_later::Later;
use crate::body::places::{is_place, place_root, set_place_mode};
use crate::body::recheck::Mark;
use crate::body::{FnCx, LocalKind, Want};
use crate::collect::export_of;
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    self, AdtKind, DefId, ExprKind as H, Intrinsic, StmtKind as S, TyId, TyKind, UseMode,
};

/// The export by which a runtime asks for its JSX to be written.
pub(crate) const ASKS: &str = "jsxWriteChild";

/// What a runtime with an output exports.
#[derive(Clone, Copy)]
pub(crate) struct Writer {
    /// `JSX.Out`.
    pub out: TyId,
    text: DefId,
    child: DefId,
    /// What an intrinsic element is written with; without it, one is a value.
    tags: Option<Tags>,
    /// `jsxWriteKey(out, key)` (optional): the `key` of what is written next.
    pub key: Option<DefId>,
    /// `jsxWritten(write)`: what a function that only writes gives, as a value.
    pub written: DefId,
    /// The tags whose children are no markup (`write_raw.rs`), where the runtime names some.
    pub(super) raw: Option<super::write_raw::RawChildren>,
}

#[derive(Clone, Copy)]
struct Tags {
    /// `jsxWriteAttr(out, name, value)`.
    attr: DefId,
    /// Its `value` is a type parameter: it takes a text, number, boolean or function as it is, not as a
    /// `JSX.AttrValue`.
    any_value: bool,
    parts: Parts,
    /// `jsxMarkupBuilder(out)` (optional, with `jsxWriteMarkup`): the `StringBuilder` markup goes to.
    builder: Option<DefId>,
}

/// How the parts of an element known at compile time are written.
#[derive(Clone, Copy)]
enum Parts {
    /// `jsxWriteMarkup(out, markup)`: in one string, as in a template (`precompile`).
    Markup(DefId),
    /// `jsxWriteOpen(out, tag)` and `jsxWriteClose(out, tag)`.
    Tags(DefId, DefId),
}

/// The output exports of runtime module `t`: `Some(None)` when it doesn't ask, `None` once an
/// incomplete set was reported.
pub(super) fn writer(cx: &mut Ctx, t: usize, source: &str, at: Span) -> Option<Option<Writer>> {
    let Some(child) = function(cx, t, ASKS) else {
        return Some(None);
    };
    let find = |name| function(cx, t, name);
    let (text, written) = (find("jsxWriteText"), find("jsxWritten"));
    let markup = find("jsxWriteMarkup").map(Parts::Markup);
    let around = (find("jsxWriteOpen"), find("jsxWriteClose"));
    let (attr, key) = (find("jsxWriteAttr"), find("jsxWriteKey"));
    let parts = match around {
        _ if markup.is_some() => markup,
        (Some(open), Some(close)) => Some(Parts::Tags(open, close)),
        _ => None,
    };
    let tags = match (attr, parts) {
        (Some(attr), Some(parts)) => {
            let value = cx.fn_info(attr).params.last().map(|p| p.ty);
            Some(Some(Tags {
                attr,
                any_value: value.is_some_and(|t| matches!(cx.ty.kind(t), TyKind::Param(_))),
                parts,
                builder: markup.and(find("jsxMarkupBuilder")),
            }))
        }
        (None, None) if around == (None, None) => Some(None),
        _ => None,
    };
    let out = type_export(cx, t, "Out", at);
    let (Some(out), Some(text), Some(written), Some(tags)) = (out, text, written, tags) else {
        cx.error(
            Diagnostic::error(
                format!("the JSX provider '{source}' exports `{ASKS}` but not all that writing to an output needs"),
                at,
            )
            .with_note("it needs a type `Out`, `jsxWriteText`, `jsxWriteChild` and `jsxWritten`; for intrinsic elements also `jsxWriteAttr`, and `jsxWriteMarkup` or both `jsxWriteOpen` and `jsxWriteClose` (docs/internals/contracts/jsx.md)"),
        );
        return None;
    };
    for name in ["jsxTextSeparator", "jsxSoleEmpty"] {
        if export_of(cx, t, name).is_some() {
            cx.error(Diagnostic::error(
                format!("the JSX provider '{source}' exports `{name}`, which JSX written to an output doesn't have"),
                at,
            ));
            return None;
        }
    }
    Some(Some(Writer {
        out,
        text,
        child,
        tags,
        key,
        written,
        raw: None,
    }))
}

impl Writer {
    /// Does its `jsxWriteAttr` take a value of any type?
    pub(super) fn any_value(&self) -> bool {
        self.tags.is_some_and(|t| t.any_value)
    }

    /// `jsxWriteMarkup`, where the runtime has it.
    pub(super) fn markup(&self) -> Option<DefId> {
        match self.tags?.parts {
            Parts::Markup(d) => Some(d),
            Parts::Tags(..) => None,
        }
    }
}

/// The statements that write, with the static markup not written yet.
pub(super) struct Writing<'p> {
    pub p: &'p Provider,
    pub w: Writer,
    pub markup: String,
    pub stmts: Vec<hir::Stmt>,
    /// For an element that is a value: what its function writes (`write_later.rs`). `stmts` only
    /// evaluate the parts then.
    pub later: Option<Vec<Later>>,
    /// Where in `later` the `key`s of the elements around this place go.
    pub keys: Vec<usize>,
}

impl<'p> Writing<'p> {
    pub(super) fn new(p: &'p Provider, w: Writer) -> Self {
        Writing {
            p,
            w,
            markup: String::new(),
            stmts: vec![],
            later: None,
            keys: vec![],
        }
    }

    pub(super) fn run(&mut self, h: hir::Expr) {
        let span = h.span;
        self.stmts.push(hir::Stmt {
            kind: S::Expr(h),
            span,
        });
    }
}

impl FnCx<'_, '_> {
    /// Writes `e`, what a function gives or a child.
    pub(super) fn write_value(&mut self, t: &mut Writing<'_>, e: &ast::Expr) {
        if t.later.is_some() && !matches!(&e.kind, ast::ExprKind::Jsx(_) | ast::ExprKind::Paren(_))
        {
            // (A condition or a list calls what it calls now.)
            return self.write_expr(t, e);
        }
        match &e.kind {
            ast::ExprKind::Paren(x) => self.write_value(t, x),
            ast::ExprKind::Jsx(el) => self.write_element(t, el),
            ast::ExprKind::Cond { cond, then, els } if may_write(e) => {
                self.write_if(t, cond, then, els, e.span)
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::And,
                lhs,
                rhs,
            } if may_write(rhs) => match self.not_so(lhs) {
                Some(shown) => self.write_if(t, lhs, rhs, &shown, e.span),
                None => self.write_expr(t, e),
            },
            _ => {
                if !self.write_list(t, e) {
                    self.write_expr(t, e);
                }
            }
        }
    }

    /// Any other expression: a value.
    fn write_expr(&mut self, t: &mut Writing<'_>, e: &ast::Expr) {
        let h = self.expr(e, Some(t.p.child), Want::Move);
        self.write_made(t, h);
    }

    /// What `cond && <b/>` gives when `cond` doesn't hold, which is a child too (`n && <b/>` shows the 0
    /// of a number): `false`, the nothing of an object that may be none, or what a variable or field
    /// holds, read again. `None` for a call's text or number, which can't be.
    fn not_so(&mut self, cond: &ast::Expr) -> Option<ast::Expr> {
        let h = self.checked_alone(cond)?;
        let lit = |l| synthetic(ast::ExprKind::Lit(l), cond.span);
        if h.ty == self.cx.ty.bool_ {
            return Some(lit(ast::Lit::Bool(false)));
        }
        let some = self.cx.ty.opt_payload(h.ty);
        let object = some.is_some_and(|t| match self.cx.ty.kind(t) {
            TyKind::Array(_) => true,
            TyKind::Adt(d, _) => (self.cx.adt(*d)).is_some_and(|a| {
                matches!(a.kind, AdtKind::Class | AdtKind::Anon | AdtKind::Struct)
            }),
            _ => false,
        });
        match self.cx.ty.nothing_of(h.ty) {
            Some(hir::Nothing::Null) if object => Some(lit(ast::Lit::Null)),
            Some(hir::Nothing::Undefined) if object => Some(lit(ast::Lit::Undefined)),
            _ => {
                let t = some.unwrap_or(h.ty);
                let shown = [
                    self.cx.ty.f64,
                    self.cx.ty.i64,
                    self.cx.ty.str_,
                    self.cx.ty.bool_,
                ];
                (self.read_again(&h) && shown.contains(&t)).then(|| cond.clone())
            }
        }
    }

    /// Writes the value `h`; one of a call that gives nothing is only run.
    pub(super) fn write_made(&mut self, t: &mut Writing<'_>, h: hir::Expr) {
        let span = h.span;
        if h.ty == self.cx.ty.unit && t.later.is_none() {
            self.end_markup(t, span);
            return t.run(h);
        }
        if h.ty == self.cx.ty.str_ {
            return self.write_call(t, t.w.text, "jsxWriteText", vec![h], span);
        }
        let h = self.as_child(t.p, h);
        self.write_call(t, t.w.child, ASKS, vec![h], span);
    }

    /// Text between tags, folded into the markup; one with a `'` is the provider's to escape. (A value of the
    /// program never is markup, not one known at compile time either: a literal may be a `define`'s.)
    fn write_text(&mut self, t: &mut Writing<'_>, s: &str, span: Span) {
        if t.w.markup().is_some() && !s.contains('\'') {
            return t.markup.push_str(&escape_html(s));
        }
        let h = self.str_lit(s, span);
        self.write_call(t, t.w.text, "jsxWriteText", vec![h], span);
    }

    /// `name(out, …args)`, after the markup before it.
    pub(super) fn write_call(
        &mut self,
        t: &mut Writing<'_>,
        d: DefId,
        name: &str,
        mut args: Vec<hir::Expr>,
        span: Span,
    ) {
        self.end_markup(t, span);
        if t.later.is_some() {
            return self.write_call_later(t, d, name, args, span);
        }
        for h in &mut args {
            if self.may_be_output(h) {
                let held = std::mem::replace(h, self.error_expr(span));
                *h = self.temp("part", held, &mut t.stmts);
            } else if is_place(h) {
                // Only read: a variable's element may be written again.
                set_place_mode(h, UseMode::Borrow);
            }
        }
        args.insert(0, self.output(&t.w, span));
        let call = self.jsx_call(t.p, d, name, args, span);
        t.run(call);
    }

    /// The output the function being checked writes to.
    pub(super) fn output(&mut self, w: &Writer, span: Span) -> hir::Expr {
        self.expr(&ident(OUT_PARAM, span), Some(w.out), Want::Borrow)
    }

    /// Writes the static markup so far, before something that is run.
    pub(super) fn end_markup(&mut self, t: &mut Writing<'_>, span: Span) {
        if t.markup.is_empty() {
            return;
        }
        let markup = std::mem::take(&mut t.markup);
        if let Some(later) = &mut t.later {
            return later.push(Later::Markup(markup, span));
        }
        let d =
            t.w.markup()
                .expect("ICE: markup for a runtime that takes none");
        // Under `velt dev` it stays a call of the runtime's own function: a save of the text alone is an
        // edit of a literal then, which one of std's functions is given isn't (`kept_shape`).
        let builder = t.w.tags.and_then(|t| t.builder);
        if let Some(b) = builder.filter(|_| !self.cx.lazy.jit) {
            let out = self.output(&t.w, span);
            let builder = self.jsx_call(t.p, b, "jsxMarkupBuilder", vec![out], span);
            let append = ast::Ident {
                name: "append".to_string(),
                span,
            };
            let markup = super::attrs::str_lit_ast(&markup, span);
            let call = self.method_call_on(builder, &append, &[], &[markup], None, span);
            return t.run(call);
        }
        let markup = self.str_lit(&markup, span);
        self.write_call(t, d, "jsxWriteMarkup", vec![markup], span);
    }

    /// Statement `s`, whose [`shown`] expressions are written.
    fn write_stmt(&mut self, t: &mut Writing<'_>, s: ast::StmtKind, span: Span) {
        self.end_markup(t, span);
        self.stmts_into(&[ast::Stmt { kind: s, span }], &mut t.stmts);
    }

    fn write_if(
        &mut self,
        t: &mut Writing<'_>,
        cond: &ast::Expr,
        then: &ast::Expr,
        els: &ast::Expr,
        span: Span,
    ) {
        let s = ast::StmtKind::If {
            cond: Box::new(cond.clone()),
            then: shown(then),
            els: Some(Box::new(ast::Stmt {
                kind: ast::StmtKind::Block(shown(els)),
                span: els.span,
            })),
        };
        self.write_stmt(t, s, span);
    }

    /// `xs.map((x) => <…/>)` of an array: `xs.forEach((x) => <…/>)`, whose function writes. It is
    /// called for the same elements, in the same order, with the same arguments.
    fn write_list(&mut self, t: &mut Writing<'_>, e: &ast::Expr) -> bool {
        let Some((object, row)) = list_of(e) else {
            return false;
        };
        // (Elsewhere such a child is a mistake the runtime's types tell of.)
        let child = self.cx.ty.core(t.p.child).unwrap_or(t.p.child);
        let members = self.cx.union_members(child).unwrap_or_else(|| vec![child]);
        let rows: Vec<TyId> = (members.into_iter())
            .filter_map(|m| self.cx.ty.array_elem(m))
            .collect();
        if !rows.into_iter().any(|row| self.fits(t.p.element, row)) {
            return false;
        }
        let of = match self.checked_alone(object) {
            Some(h) if matches!(self.cx.ty.kind(h.ty), TyKind::Array(_)) => h,
            _ => return false,
        };
        let mut each = e.clone();
        if let ast::ExprKind::Call { callee, .. } = &mut each.kind {
            if let ast::ExprKind::Member { prop, .. } = &mut callee.kind {
                prop.name = "forEach".to_string();
            }
        }
        self.end_markup(t, e.span);
        if self.may_be_output(&of) {
            let list = self.held_list(t, object);
            if let ast::ExprKind::Call { callee, .. } = &mut each.kind {
                if let ast::ExprKind::Member { object, .. } = &mut callee.kind {
                    **object = list;
                }
            }
        }
        let outer = self.jsx_row.replace(row.span);
        let h = self.expr(&each, None, Want::Move);
        self.jsx_row = outer;
        t.run(h);
        true
    }

    /// `const list = props.items;` before a list, and the name to read it by, where a row may not
    /// change what it is in ([`Self::may_be_output`]).
    fn held_list(&mut self, t: &mut Writing<'_>, list: &ast::Expr) -> ast::Expr {
        let name = ast::Ident {
            name: self.made_up_name("list"),
            span: list.span,
        };
        let read = ident(&name.name, name.span);
        let h = self.expr(list, None, Want::Move);
        let local = self.declare_local_mut(&name, h.ty, LocalKind::Let, false);
        let init = Some(h);
        t.stmts.push(hir::Stmt {
            kind: S::Let { local, init },
            span: list.span,
        });
        read
    }

    /// A name for a variable of the compiler's, another for each in a function. (Not by its place in the
    /// text, which a save of what is before it moves.)
    pub(super) fn made_up_name(&self, what: &str) -> String {
        format!("<JSX {what} {}>", self.f.locals.len())
    }

    /// Is `h` part of a parameter that may be the output itself, for all that is known of a function
    /// value's arguments (`ownership/exclusive`)? A call given both would refuse it: it is held in a
    /// variable first, which shares it. (A text is, wherever it goes.)
    fn may_be_output(&mut self, h: &hir::Expr) -> bool {
        self.f.kind == FnKind::Closure
            && h.ty != self.cx.ty.str_
            && !self.cx.is_copy(h.ty)
            && is_place(h)
            && place_root(h)
                .is_some_and(|l| self.f.kinds.get(l.0 as usize) == Some(&LocalKind::Param))
    }

    pub(super) fn write_element(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        // (The object of a value has its key, where the runtime is told of none.)
        let keyed = t.later.is_some() && t.w.key.is_none() && el.attrs.iter().any(is_key);
        let written = match &el.name {
            _ if keyed => false,
            None => {
                self.jsx_key_before(t, el);
                self.write_children(t, el);
                self.jsx_key_after(t, el);
                true
            }
            Some(name) => match intrinsic_tag(name) {
                Some(tag) => self.write_intrinsic(t, el, &tag, name.span()),
                None => t.later.is_none() && self.write_component(t, el, name),
            },
        };
        if !written {
            let h = self.jsx_element(t.p, el);
            self.write_made(t, h);
        }
    }

    /// `jsxWriteKey(out, key)` before an element with a `key`, where the runtime has it.
    pub(super) fn jsx_key_before(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        let (Some(d), Some(key)) = (t.w.key, el.attrs.iter().find(|a| is_key(a))) else {
            return;
        };
        if t.later.is_some() {
            // (Evaluated after the children, `write_key_later`.)
            self.end_markup(t, el.span);
            let at = t.later.as_ref().map_or(0, |l| l.len());
            return t.keys.push(at);
        }
        if let ast::JsxAttr::Named { value, span, .. } = key {
            let (h, _) = self.attr_value(t.p, value, None, *span);
            self.write_call(t, d, "jsxWriteKey", vec![h], *span);
        }
    }

    /// Without `jsxWriteKey`: what a `key` calls is run, after the children as in `jsx(…, key)`.
    fn jsx_key_after(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        if t.w.key.is_some() {
            return self.write_key_later(t, el);
        }
        let key = self.jsx_key(t.p, el);
        if !self.only_reads(&key) {
            self.end_markup(t, key.span);
            t.run(key);
        }
    }

    fn write_children(&mut self, t: &mut Writing<'_>, el: &ast::JsxElement) {
        for c in real_children(&el.children) {
            match c {
                ast::JsxChild::Text { value, span } => self.write_text(t, value, *span),
                ast::JsxChild::Expr { expr: Some(e), .. } => self.write_value(t, e),
                ast::JsxChild::Element(el) => self.write_element(t, el),
                _ => {
                    let mut h = self.child_value(t.p, c, t.p.child);
                    h.span = child_span(c);
                    self.write_made(t, h);
                }
            }
        }
    }

    /// `<tag …>…</tag>`; false (nothing checked) for one the runtime's `jsx` makes: one with a
    /// spread, or one its template can't hold either (`precompile`).
    pub(super) fn write_intrinsic(
        &mut self,
        t: &mut Writing<'_>,
        el: &ast::JsxElement,
        tag: &str,
        tag_span: Span,
    ) -> bool {
        let Some(Tags { attr, parts, .. }) = t.w.tags else {
            return false;
        };
        let spread = |a: &ast::JsxAttr| matches!(a, ast::JsxAttr::Spread { .. });
        let fits = match parts {
            // (A `key` is evaluated all the same.)
            Parts::Markup(_) => {
                let mut bare = el.clone();
                bare.attrs.retain(|a| !is_key(a));
                precompilable(t.p, &bare, tag)
            }
            Parts::Tags(..) => !el.attrs.iter().any(spread),
        };
        if !fits {
            return false;
        }
        self.jsx_key_before(t, el);
        self.intrinsic_type_args(el, tag);
        self.void_children(t.p, el, tag);
        let (mut lets, mut open) = (vec![], super::open_spread::Open::default());
        let to = (&mut lets, &mut open);
        let Some(attrs) = self.intrinsic_attrs(t.p, el, tag, tag_span, to) else {
            self.jsx_loose(t.p, el);
            return true;
        };
        let name = self.str_lit(tag, tag_span);
        match parts {
            Parts::Markup(_) => t.markup.push_str(&format!("<{tag}")),
            Parts::Tags(open, _) => {
                self.write_call(t, open, "jsxWriteOpen", vec![name.clone()], tag_span)
            }
        }
        let folds = matches!(parts, Parts::Markup(_));
        // What of the opening tag the source says (`write_raw.rs`), and whether that is all of it.
        let (mut opens, mut fixed) = (format!("<{tag}"), true);
        for a in attrs {
            match a.fixed {
                Some(Fixed::Text(s)) if folds && !s.contains('\'') => {
                    let text = format!(" {}=\"{}\"", a.name, escape_html(&s));
                    opens.push_str(&text);
                    t.markup.push_str(&text);
                }
                Some(Fixed::Bare) if folds => {
                    opens.push_str(&format!(" {}", a.name));
                    t.markup.push_str(&format!(" {}", a.name));
                }
                _ => {
                    fixed = false;
                    let span = a.value.span;
                    let name = self.str_lit(&a.name, span);
                    let value = a.own.unwrap_or(a.value);
                    self.write_call(t, attr, "jsxWriteAttr", vec![name, value], span);
                }
            }
        }
        match parts {
            Parts::Markup(_) => {
                t.markup.push('>');
                opens.push('>');
                let raw = t.w.raw.filter(|r| r.has(self.cx, tag));
                if let Some(raw) = raw {
                    self.write_raw_children(t, &raw, el, (tag, &opens, fixed));
                    t.markup.push_str(&format!("</{tag}>"));
                } else if !t.p.is_void(tag) {
                    self.write_children(t, el);
                    t.markup.push_str(&format!("</{tag}>"));
                }
            }
            Parts::Tags(_, close) => {
                self.write_children(t, el);
                self.write_call(t, close, "jsxWriteClose", vec![name], el.span);
            }
        }
        self.jsx_key_after(t, el);
        true
    }

    /// `e`, checked to see what it is and then as if it had not been; `None` with an error of its own.
    pub(super) fn checked_alone(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        self.checked_alone_as(e, |_, h| h)
    }

    /// What `is` says of `e`, asked while the variables it captures are known; else as
    /// [`Self::checked_alone`].
    pub(super) fn checked_alone_as<T>(
        &mut self,
        e: &ast::Expr,
        is: impl FnOnce(&Self, hir::Expr) -> T,
    ) -> Option<T> {
        let mark = Mark::here(self.cx);
        // As for a list that is tried (`list_fold`).
        let frames = (
            self.f.clone(),
            self.outer.clone(),
            self.refused_reads.clone(),
            self.literal.clone(),
        );
        let h = self.expr(e, None, Want::Borrow);
        let found = (!mark.own_failed(self.cx)).then(|| is(self, h));
        mark.rollback_keeping_bodies(self.cx);
        (self.f, self.outer, self.refused_reads, self.literal) = frames;
        found
    }
}

/// The array and the function of a list, `xs.map((x) => <…/>)`.
fn list_of(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Expr)> {
    let ast::ExprKind::Call {
        callee,
        args,
        optional: false,
        type_args,
    } = &e.kind
    else {
        return None;
    };
    let ast::ExprKind::Member {
        object,
        prop,
        optional: false,
    } = &callee.kind
    else {
        return None;
    };
    let [row] = args.as_slice() else { return None };
    (prop.name == "map" && type_args.is_empty() && gives_jsx(row)).then_some((object, row))
}

/// Does `e` hold JSX that is written, itself or in a list?
pub(super) fn may_write(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Jsx(_) => true,
        ast::ExprKind::Paren(x) => may_write(x),
        ast::ExprKind::Cond { then, els, .. } => may_write(then) || may_write(els),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::And,
            rhs,
            ..
        } => may_write(rhs),
        _ => list_of(e).is_some(),
    }
}

impl FnCx<'_, '_> {
    /// Is `h` a literal or a variable's or field's value, converted at most? Then nothing is lost
    /// when it is not evaluated.
    pub(super) fn only_reads(&mut self, h: &hir::Expr) -> bool {
        match &h.kind {
            H::Lit(_) => true,
            H::WrapSome(x) => self.only_reads(x),
            H::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::ToString),
                args,
            } => args.iter().all(|x| self.only_reads(x)),
            _ => self.read_again(h),
        }
    }

    /// [`reads_again`], and not out of a `Proxy`, whose handler each read calls.
    fn read_again(&mut self, h: &hir::Expr) -> bool {
        reads_again(h) && !self.proxied_place(h)
    }
}

/// Is `h` a variable, or a field or element of one by way of such, whose reading calls nothing? (Not
/// `items[next()]` or `make().field`.) Read twice, or not at all, it is the same.
fn reads_again(h: &hir::Expr) -> bool {
    match &h.kind {
        H::Local(..) | H::Global(_) => true,
        H::Field { base, .. } | H::UnwrapSome(base, _) | H::UnwrapVariant { expr: base, .. } => {
            reads_again(base)
        }
        H::Downcast(x) => reads_again(x),
        H::Index { base, index, .. } => reads_again(base) && index_reads(index),
        _ => false,
    }
}

fn index_reads(i: &hir::Expr) -> bool {
    match &i.kind {
        H::Lit(_) => true,
        H::Cast(x) => index_reads(x),
        _ => reads_again(i),
    }
}

/// `{ e }` as a statement that writes `e` (`FnCx::expr_stmt`): the child of a fragment without a
/// node of its own.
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

pub(super) fn ident(name: &str, span: Span) -> ast::Expr {
    let name = name.to_string();
    synthetic(ast::ExprKind::Ident(ast::Ident { name, span }), span)
}
