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

use super::children::real_children;
use super::provider::Provider;
use crate::any::Dynamic;
use crate::body::recheck::Mark;
use crate::body::FnCx;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// Reports children of `el` (a `<tag>`) that are none of the declared type `ty`.
    pub(super) fn tag_children(&mut self, p: &Provider, el: &ast::JsxElement, tag: &str, ty: TyId) {
        let kids = real_children(&el.children);
        let core = |t| self.cx.ty.core(t).unwrap_or(t);
        let any = matches!(
            self.cx.dynamic(core(ty)),
            Some(Dynamic::Any | Dynamic::Unknown)
        );
        let all = any || core(ty) == core(p.child);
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
        self.children_prop(p, kids, ty, tag);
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
