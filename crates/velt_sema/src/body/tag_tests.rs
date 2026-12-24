//! Tests of a member that tells the members of a union apart in TypeScript, but whose type is no
//! literal here (#5790): `x.ok === "y"`, `if (p.success)` or `switch (v.kind)` of a value made by
//! `{ ok: "y" as const, v: 1 }`. Such a tag is a `string` until the program needs its literal type
//! (`kept_literals`), and no declared type asks for it. So a check that ends with errors in a program
//! with such tests asks for the literal types of the tags tested: of those the value tested comes
//! from, and if errors are left, of every one written for a member of that name. Only errors that can
//! come from such a value ask ([`TagTests::may_cause`]), as each check costs as much as the first.
//!
//! Object literals written at one place (`on ? { t: "c" as const, r: 2 } : { t: "s" as const, w: 3 }`,
//! the elements of an array) join to one object type, but for those with different tags, which are
//! the members of a union then (`expr::differing_objects`).

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::FnCx;
use crate::defs::FnSource;

/// The tests this round found.
#[derive(Clone, Default)]
pub(crate) struct TagTests {
    /// The value whose member is tested, and the member's name.
    found: Vec<(Span, String)>,
    /// The functions, and the statements outside one, with such tests, each once in a row.
    around: Vec<Span>,
    seen: FxHashSet<Span>,
}

impl TagTests {
    pub(super) fn found(&self) -> &[(Span, String)] {
        &self.found
    }

    /// Can one of `errors` come from a tested tag that is no literal: it is in code that tests one,
    /// or it is about a type that has such a member, a union or a nothing (what the test left)?
    pub(super) fn may_cause<'d>(&self, errors: impl Iterator<Item = &'d Diagnostic>) -> bool {
        if self.found.is_empty() {
            return false;
        }
        let mut around = self.around.clone();
        around.sort_by_key(|s| (s.file.0, s.lo));
        let names: FxHashSet<&str> = self.found.iter().map(|(_, n)| n.as_str()).collect();
        let mut errors = errors.filter(|d| d.is_error());
        errors.any(|d| {
            let within = d.labels.first().is_some_and(|l| {
                let at = (l.span.file.0, l.span.lo);
                let i = around.partition_point(|s| (s.file.0, s.lo) <= at);
                i.checked_sub(1)
                    .is_some_and(|i| around[i].file == l.span.file && l.span.hi <= around[i].hi)
            });
            let labels = d.labels.iter().map(|l| &l.message);
            let mut texts = labels.chain(&d.notes).chain([&d.message]);
            within || texts.any(|t| names_tagged(t, &names))
        })
    }
}

/// Does a message name a union, a nothing or an object type with a member of `names`?
fn names_tagged(text: &str, names: &FxHashSet<&str>) -> bool {
    let words = |c: char| !(c.is_alphanumeric() || c == '_' || c == '$');
    text.contains(" | ")
        || text.split(words).any(|w| matches!(w, "null" | "undefined"))
        || (text.split(": ")).any(|t| names.contains(t.rsplit(words).next().unwrap_or(t)))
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
        let around = self.code_around(object.span);
        let tests = &mut self.cx.tag_tests;
        if tests.seen.insert(object.span) {
            tests.found.push((object.span, prop.name.clone()));
            if let Some(s) = around.filter(|s| tests.around.last() != Some(s)) {
                tests.around.push(s);
            }
        }
    }

    /// The body of the function being checked, or the statement of the module that `at` is in.
    fn code_around(&self, at: Span) -> Option<Span> {
        let f = self.cx.fn_info(self.body_def?);
        let (body, name) = match f.source.get()? {
            FnSource::Decl(d) => {
                let body = super::driver::decl_body(self.cx.modules[f.module], d);
                (body, d.sig.name.span)
            }
            FnSource::Default(_, b) => return Some(b.span),
        };
        // The functions that hold a module's statements have a name with an empty span
        // (`crate::module_scripts`).
        if name.lo < name.hi {
            return Some(body.span);
        }
        let i = body.stmts.partition_point(|s| s.span.lo <= at.lo);
        Some(body.stmts.get(i.checked_sub(1)?)?.span)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which errors make a program with a test of `x.ok` be checked again.
    #[test]
    fn only_an_error_a_tag_may_cause_asks_for_it() {
        let names = FxHashSet::from_iter(["ok"]);
        for text in [
            "no field `v` on type `{ ok: string; e: string }`",
            "expected `Shape`, found `{ v: f64, ok: string }`",
            "value of type `f64 | undefined` may be undefined",
            "expected `number | string`",
            "this may be null",
        ] {
            assert!(names_tagged(text, &names), "{text}");
        }
        for text in [
            "expected `f64`, found `string`",
            "no field `v` on type `{ book: string; e: string }`",
            "cannot find `ok` in this scope",
        ] {
            assert!(!names_tagged(text, &names), "{text}");
        }
    }
}
