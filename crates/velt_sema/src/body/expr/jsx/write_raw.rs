//! Tags whose children are no markup (docs/internals/contracts/jsx.md "Children that are no
//! markup"): a runtime that writes markup may export a type [`TAGS`], a union of tag names, and a
//! function [`WRITE`]. In a written element with such a tag, every child, text of the source too, goes
//! to `jsxWriteRaw(out, tag, open, fixed, child, source)` as a value, in place of `jsxWriteMarkup`,
//! `jsxWriteText` and `jsxWriteChild`; `source` where it is text of the source ([`of_source`]). Which tags these are, and what is done with a child, is the
//! runtime's to say: the compiler knows no tag.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::children::{child_span, real_children};
use super::component::synthetic;
use super::provider::{function, type_export};
use super::write::{Writer, Writing};
use crate::body::{FnCx, Want};
use crate::collect::export_of;
use crate::ctx::Ctx;
use crate::hir::{DefId, LitValue, TyId, TyKind};

/// The type a runtime names the tags with: `export type RawChildren = "script" | "style";`.
pub(crate) const TAGS: &str = "RawChildren";
/// The function their children go to.
pub(crate) const WRITE: &str = "jsxWriteRaw";

/// What a runtime says of tags whose children are no markup.
#[derive(Clone, Copy)]
pub(crate) struct RawChildren {
    /// The type that names the tags ([`tag_names`]).
    tags: TyId,
    /// `jsxWriteRaw(out, tag, open, fixed, child, source)`.
    write: DefId,
    /// The type of its `child`.
    child: TyId,
    /// It takes `source`, which it may leave out.
    source: bool,
}

impl RawChildren {
    /// Is `tag` one of them? Asked only of an element of a runtime that names some.
    pub(super) fn has(&self, cx: &mut Ctx, tag: &str) -> bool {
        tag_names(cx, self.tags).is_some_and(|names| names.iter().any(|t| t == tag))
    }
}

/// The tags of runtime module `t` whose children are no markup: `Some(None)` where it names none,
/// `None` once a [`TAGS`] or [`WRITE`] of another form was reported.
pub(super) fn raw_children(
    cx: &mut Ctx,
    t: usize,
    source: &str,
    at: Span,
    writer: Option<&Writer>,
) -> Option<Option<RawChildren>> {
    if export_of(cx, t, TAGS).is_none() {
        return Some(None);
    }
    let refuse = |cx: &mut Ctx, what: String, note: &str| {
        let head = format!("the JSX provider '{source}' exports `{TAGS}`, {what}");
        cx.error(Diagnostic::error(head, at).with_note(format!(
            "{note} (docs/internals/contracts/jsx.md \"Children that are no markup\")"
        )));
        None
    };
    let tags = type_export(cx, t, TAGS, at).filter(|ty| tag_names(cx, *ty).is_some());
    let Some(tags) = tags else {
        return refuse(
            cx,
            "which must be a type of tag names".to_string(),
            &format!("write it as `export type {TAGS} = \"script\" | \"style\";`"),
        );
    };
    if writer.and_then(Writer::markup).is_none() {
        return refuse(
            cx,
            "but writes no markup".to_string(),
            &format!("`{WRITE}` gets the markup an element opens with, which only a runtime with `jsxWriteMarkup` has"),
        );
    }
    let form = format!(
        "it is `{WRITE}(out: Out, tag: string, open: string, fixed: boolean, child: …, source: boolean): void`, with the type of what a child may be; it may leave out `source`"
    );
    let Some(write) = function(cx, t, WRITE) else {
        return refuse(cx, format!("but no function `{WRITE}`"), &form);
    };
    let f = cx.fn_info(write);
    let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
    let ret = f.ret;
    let generic = (params.iter()).any(|p| matches!(cx.ty.kind(*p), TyKind::Param(_)));
    let (str_, bool_, unit) = (cx.ty.str_, cx.ty.bool_, cx.ty.unit);
    let out = writer.map(|w| w.out);
    let fits = match params[..] {
        [o, tag, open, fixed, _, ref source @ ..] => {
            Some(o) == out
                && tag == str_
                && open == str_
                && fixed == bool_
                && matches!(source, [] | [_])
                && source.iter().all(|s| *s == bool_)
                && ret == unit
        }
        _ => false,
    };
    if !fits || generic {
        return refuse(cx, format!("but its `{WRITE}` is of another form"), &form);
    }
    Some(Some(RawChildren {
        tags,
        write,
        child: params[4],
        source: params.len() == 6,
    }))
}

/// Is child `c` text of the source: text between tags, or a text literal in braces, in quotes or as a
/// template without values? Not what a name stands for, were it a constant.
fn of_source(c: &ast::JsxChild) -> bool {
    let ast::JsxChild::Expr { expr: Some(e), .. } = c else {
        return matches!(c, ast::JsxChild::Text { .. });
    };
    let mut e = e;
    while let ast::ExprKind::Paren(x) = &e.kind {
        e = x;
    }
    match &e.kind {
        ast::ExprKind::Lit(ast::Lit::Str(_)) => true,
        ast::ExprKind::Template { exprs, .. } => exprs.is_empty(),
        _ => false,
    }
}

/// The names in `ty`, a text literal or a union of them; `None` for any other type, and for none.
fn tag_names(cx: &mut Ctx, ty: TyId) -> Option<Vec<String>> {
    let members = cx.union_members(ty).unwrap_or_else(|| vec![ty]);
    let names: Option<Vec<String>> = (members.iter())
        .map(|m| match cx.ty.kind(*m) {
            TyKind::Literal(LitValue::Str(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        })
        .collect();
    names.filter(|n| !n.is_empty())
}

impl FnCx<'_, '_> {
    /// The children of `<tag …>` whose children are no markup. Each is a value for `jsxWriteRaw`, text of
    /// the source as the text it stands for (entities read, nothing escaped: what reads such an element
    /// undoes none), with the markup the element opens with as far as the source says it (`open`), and
    /// whether that is all of it (`fixed`).
    pub(super) fn write_raw_children(
        &mut self,
        t: &mut Writing<'_>,
        raw: &RawChildren,
        el: &ast::JsxElement,
        (tag, open, fixed): (&str, &str, bool),
    ) {
        for c in real_children(&el.children) {
            if matches!(c, ast::JsxChild::Element(_)) && !self.fits(t.p.element, raw.child) {
                self.element_refused(t, raw, tag, child_span(c));
                continue;
            }
            let mut h = self.child_value(t.p, c, raw.child);
            h.span = child_span(c);
            self.write_raw(t, raw, (tag, open, fixed), h, of_source(c));
        }
    }

    /// An element between the tags of one whose children are no markup, in a runtime whose `jsxWriteRaw`
    /// takes no element.
    fn element_refused(&mut self, t: &Writing<'_>, raw: &RawChildren, tag: &str, span: Span) {
        let takes = self.cx.display(raw.child);
        self.cx.error(
            Diagnostic::error(
                format!("an element can't be a child of <{tag}>, whose children are no markup"),
                span,
            )
            .with_note(format!(
                "the JSX provider '{}' names <{tag}> in `{TAGS}`, and its `{WRITE}` takes a child of type `{takes}`: write a value of that type here",
                t.p.source
            )),
        );
    }

    /// `jsxWriteRaw(out, tag, open, fixed, child, source)`.
    fn write_raw(
        &mut self,
        t: &mut Writing<'_>,
        raw: &RawChildren,
        (tag, open, fixed): (&str, &str, bool),
        child: crate::hir::Expr,
        source: bool,
    ) {
        let span = child.span;
        let bool_lit = |s: &mut Self, is: bool| {
            let is = synthetic(ast::ExprKind::Lit(ast::Lit::Bool(is)), span);
            s.expr(&is, Some(s.cx.ty.bool_), Want::Move)
        };
        let fixed = bool_lit(self, fixed);
        let mut args = vec![
            self.str_lit(tag, span),
            self.str_lit(open, span),
            fixed,
            child,
        ];
        if raw.source {
            args.push(bool_lit(self, source));
        }
        self.write_call(t, raw.write, WRITE, args, span);
    }
}
