//! `switch (typeof a)` on an array that may be the `undefined` box of a field a constructor left
//! unset (#4320, body/expr/maybe_undefined.rs): where the box is, JavaScript's `typeof` is
//! `"undefined"`, which takes the `case "undefined":` or else `default`, and never
//! `case "object":`.

use velt_syntax::ast;

use super::cases::{strip_parens, Scrut, ScrutKind};
use super::select::Sel;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, PatKind as P};

impl FnCx<'_, '_> {
    /// The cases of a `switch (typeof a)` with `a` an array path, where the `switch` has a
    /// `case "undefined":` or a `default` for the box to take: `case "undefined":` selects any
    /// value that is the box (`mayBeUndefined(a)`), `case "object":` only one that is not.
    /// Elsewhere the cases are as they were: lowering makes the test `false` where `a`'s type
    /// never holds the box.
    pub(super) fn undefined_box_cases(
        &mut self,
        s: &Scrut,
        cases: &[ast::SwitchCase],
        sels: &mut [(Option<Sel>, velt_common::Span)],
    ) {
        if !matches!(s.kind, ScrutKind::TypeOf) {
            return;
        }
        let tags: Vec<Option<&str>> = cases.iter().map(case_tag).collect();
        let has_default = cases.iter().any(|c| c.test.is_none());
        if !has_default && !tags.contains(&Some("undefined")) {
            return;
        }
        let span = s.expr.span;
        let Some(test) = self.maybe_undefined_test(&s.expr, span) else {
            return;
        };
        let b = self.cx.ty.bool_;
        for (tag, (sel, _)) in tags.into_iter().zip(sels.iter_mut()) {
            let Some(sel) = sel else {
                continue;
            };
            match tag {
                Some("undefined") => {
                    sel.pat = self.pat(P::Wildcard, s.expr.ty, span);
                    sel.guard = Some(test.clone());
                }
                Some("object") if sel.guard.is_none() => {
                    let no = self.mk(H::Lit(hir::Lit::Bool(false)), b, span);
                    let yes = self.mk(H::Lit(hir::Lit::Bool(true)), b, span);
                    let kind = H::If {
                        cond: Box::new(test.clone()),
                        then: Box::new(no),
                        els: Box::new(yes),
                    };
                    sel.guard = Some(self.mk(kind, b, span));
                }
                _ => {}
            }
        }
    }
}

/// The string literal `case "<tag>":` names, if it is one.
fn case_tag(c: &ast::SwitchCase) -> Option<&str> {
    match &strip_parens(c.test.as_ref()?).kind {
        ast::ExprKind::Lit(ast::Lit::Str(t)) => Some(t.as_str()),
        _ => None,
    }
}
