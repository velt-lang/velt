//! The children of an intrinsic element held against the `children` its tag's props declare
//! (`JSX.IntrinsicElements[tag]`, the field `JSX.ElementChildrenAttribute` names), as `tsc` does
//! (#8422): one child against its type, several as a list. A runtime says so what may stand in a
//! tag. Tags that declare none, or `children?: JSX.Child`, take every `JSX.Child`, as before.
//!
//! The runtime gets them as `JSX.Child` all the same: what is made of them here is thrown away. An
//! element in a child doesn't look at its own children then (it does where it is made), so a page
//! costs no more than its depth times its size.

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::children::{child_span, real_children};
use super::provider::Provider;
use crate::any::Dynamic;
use crate::body::recheck::Mark;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Reports children of `el` (a `<tag>`) that are none of the declared type `ty`.
    pub(super) fn tag_children(&mut self, p: &Provider, el: &ast::JsxElement, tag: &str, ty: TyId) {
        let kids = real_children(&el.children);
        let core = |t| self.cx.ty.core(t).unwrap_or(t);
        let any = matches!(
            self.cx.dynamic(core(ty)),
            Some(Dynamic::Any | Dynamic::Unknown)
        );
        let all = any || core(ty) == core(p.child) || self.of_some_tuple(core(ty));
        // Children of a tag the runtime names as void are an error already (`void_children`). A spread
        // child comes to these runtimes as one array.
        let void = (p.void_elements.iter().flatten()).any(|v| v == tag);
        let spread = (kids.iter()).any(|c| matches!(c, ast::JsxChild::Spread { .. }));
        if kids.is_empty() || all || void || spread || self.jsx_children_tried {
            return;
        }
        let Err(found) = self.tried_children(p, &kids, ty, tag) else {
            return;
        };
        // One that is no child at all, or has an error of its own, is reported where it is made.
        let child = match kids.len() {
            1 => p.child,
            _ => self.cx.ty.array(p.child),
        };
        if self.tried_children(p, &kids, child, tag).is_ok() {
            found.into_iter().for_each(|d| self.cx.error(d));
        }
    }

    /// Is `t` a tuple with a rest (`[Element, ...Element[]]`), or a union with a tuple in it? Which
    /// children fit one is not looked at.
    fn of_some_tuple(&mut self, t: TyId) -> bool {
        let rest = |cx: &Ctx, t| cx.tuple_rest_parts(t).is_some();
        let tuple = |cx: &Ctx, t| matches!(cx.ty.kind(t), TyKind::Tuple(_)) || rest(cx, t);
        let members = self.cx.union_members(t).unwrap_or_default();
        rest(self.cx, t) || members.into_iter().any(|m| tuple(self.cx, m))
    }

    /// Checks several children against the places of the tuple `ty`, one by one, and how many they are;
    /// one child is the tuple itself.
    fn tuple_places(
        &mut self,
        p: &Provider,
        kids: &[&ast::JsxChild],
        (ty, places): (TyId, &[TyId]),
        tag: &str,
    ) {
        let what = format!("in the children of <{tag}>");
        let span = child_span(kids[0]).to(child_span(kids[kids.len() - 1]));
        let shown = self.cx.display(ty);
        if let [only] = kids {
            let h = self.child_value(p, only, ty);
            if self.try_coerce(h, ty).is_err() {
                self.cx.err(
                    format!("This JSX tag's 'children' prop expects type '{shown}' which requires multiple children, but only a single child was provided."),
                    span,
                );
            }
            return;
        }
        let (given, most) = (kids.len(), places.len());
        if given != most {
            let found: Vec<String> = (kids.iter())
                .map(|c| {
                    let h = self.child_value(p, c, p.child);
                    let t = self.cx.widened(h.ty);
                    self.cx.display(t)
                })
                .collect();
            let count = match given > most {
                true => format!("target allows only {most}"),
                false => format!("target requires {most}"),
            };
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "Type '[{}]' is not assignable to type '{shown}'.",
                        found.join(", ")
                    ),
                    span,
                )
                .with_note(format!("Source has {given} element(s) but {count}."))
                .with_note(what),
            );
            return;
        }
        for (c, t) in kids.iter().zip(places) {
            let h = self.child_value(p, c, *t);
            self.jsx_coerce(h, *t, &what);
        }
    }

    /// The errors of the children `kids` of a `<tag>` as a `ty`, which are not reported.
    fn tried_children(
        &mut self,
        p: &Provider,
        kids: &[&ast::JsxChild],
        ty: TyId,
        tag: &str,
    ) -> Result<(), Vec<Diagnostic>> {
        let mark = Mark::here(self.cx);
        let errors = self.cx.diags.len();
        let frames = (
            self.f.clone(),
            self.outer.clone(),
            self.refused_reads.clone(),
            self.literal.clone(),
        );
        self.jsx_children_tried = true;
        match self.cx.ty.kind(self.cx.ty.core(ty).unwrap_or(ty)).clone() {
            TyKind::Tuple(places) => self.tuple_places(p, kids, (ty, &places), tag),
            _ => drop(self.children_prop(p, kids, ty, tag)),
        }
        self.jsx_children_tried = false;
        let found = match mark.own_failed(self.cx) {
            true => Err(self.cx.diags[errors..].to_vec()),
            false => Ok(()),
        };
        mark.rollback_keeping_bodies(self.cx);
        (self.f, self.outer, self.refused_reads, self.literal) = frames;
        found
    }
}
