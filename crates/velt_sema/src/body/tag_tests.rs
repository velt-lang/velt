//! Tests of a member that tells the members of a union apart in TypeScript, but whose type is no
//! literal here (#5790): `x.ok === "y"`, `if (p.success)` or `switch (v.kind)` of a value made by
//! `{ ok: "y" as const, v: 1 }`. Such a tag is a `string` until the program needs its literal type
//! (`kept_literals`), and no declared type asks for it. So a check that ends with errors in a program
//! with such tests asks for the literal types of the tags tested: of those the value tested comes
//! from, and if errors are left, of every one written for a member of that name.
//!
//! Object literals written at one place (`on ? { t: "c" as const, r: 2 } : { t: "s" as const, w: 3 }`,
//! the elements of an array) join to one object type, but for those with different tags, which are
//! the members of a union then (`expr::differing_objects`).

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;

use super::FnCx;

/// The tests this round found: the value whose member is tested, and the member's name.
#[derive(Clone, Default)]
pub(crate) struct TagTests {
    found: Vec<(Span, String)>,
    seen: FxHashSet<Span>,
}

impl TagTests {
    pub(super) fn found(&self) -> &[(Span, String)] {
        &self.found
    }
}

impl FnCx<'_, '_> {
    /// Notes that `e` is tested against a literal, or for truth, and doesn't tell the members of a
    /// union apart (module docs).
    pub(super) fn note_tag_test(&mut self, e: &ast::Expr) {
        if self.cx.scopes[self.module].is_std {
            return;
        }
        let mut e = e;
        while let ast::ExprKind::Paren(x) = &e.kind {
            e = x;
        }
        let ast::ExprKind::Member { object, prop, .. } = &e.kind else {
            return;
        };
        let tests = &mut self.cx.tag_tests;
        if tests.seen.insert(object.span) {
            tests.found.push((object.span, prop.name.clone()));
        }
    }
}
