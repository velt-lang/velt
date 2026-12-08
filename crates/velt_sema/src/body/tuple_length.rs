//! `const [a, b, c] = [1, 2];`: an array pattern naming an element past the end of the array
//! literal it takes apart, which TypeScript refuses (TS2493: the literal is a tuple of that
//! length; #4585). Velt reported nothing and stopped at run time reading past the end. Nested
//! patterns of nested literals too (`[p, [q, r, s]] = [0, [1, 2]]`). An element with a default
//! (`[a, b = 5] = [1]`) or a wildcard is fine, and so is a literal with a spread, or a
//! declaration with a written type (`const [a, b, c]: number[] = [1, 2]`), whose length
//! TypeScript doesn't know either.

use velt_common::Diagnostic;
use velt_syntax::ast::{self, ExprKind as E, PatternKind as P};

use crate::body::FnCx;

impl FnCx<'_, '_> {
    /// Reports each name of `v`'s array pattern past the end of its array literal initializer.
    pub(super) fn names_past_literal(&mut self, v: &ast::VarDecl) {
        if let (None, Some(init)) = (&v.ty, &v.init) {
            self.past_literal(&v.pattern, init);
        }
    }

    /// [`names_past_literal`](Self::names_past_literal) of pattern `p` taking apart `init`.
    fn past_literal(&mut self, p: &ast::Pattern, init: &ast::Expr) {
        let P::Array { elems, .. } = &p.kind else {
            return;
        };
        let mut init = init;
        while let E::Paren(inner) = &init.kind {
            init = inner;
        }
        let E::Array(values) = &init.kind else {
            return;
        };
        if values.iter().any(|e| matches!(e.kind, E::Spread(_))) {
            return;
        }
        let n = values.len();
        for (i, p) in elems.iter().enumerate() {
            match values.get(i) {
                Some(e) => self.past_literal(p, e),
                None if !matches!(p.kind, P::Wildcard | P::Default { .. }) => {
                    self.cx.error(
                        Diagnostic::error(
                            format!("a tuple of length {n} has no element at index {i}"),
                            p.span,
                        )
                        .with_note("TypeScript refuses this too (TS2493); give the element a default (`x = …`) or leave the name out"),
                    );
                }
                None => {}
            }
        }
    }
}
