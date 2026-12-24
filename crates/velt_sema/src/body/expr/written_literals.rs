//! Array literals whose elements the program may write through `any` (#4495): `const d: any =
//! [null, "s"]` beside `d[0] = 4`. Such an array holds any value, as an empty one does: with the
//! type of its elements a write of another type would stop the program where Node goes on.
//!
//! Only those, as an array with elements of one type is far cheaper to read once it is cast back
//! (`d as number[]`). They are told by name, module by module: the literal is what a variable, a
//! field or a member is given, and an element of something of that name is written, by an index or
//! by a method that puts values in. Another variable of the same name only makes a literal hold
//! any value that needn't. A write through another name (a parameter given the array) isn't
//! followed: it stops with a `TypeError` where the value doesn't fit.

use rustc_hash::FxHashSet;

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

use super::object_builtins::strip_parens;
use crate::body::FnCx;
use crate::hir::TyId;

/// The array methods that put a value in.
const WRITERS: [&str; 5] = ["push", "unshift", "splice", "fill", "with"];

impl FnCx<'_, '_> {
    /// Is the array literal at `span`, where a `t` is expected, one of these (module docs)?
    pub(super) fn written_literal(&mut self, t: TyId, span: Span) -> bool {
        let m = self.module;
        if !self.is_any(t) || self.cx.scopes[m].is_std {
            return false;
        }
        if !self.cx.written_literals.contains_key(&m) {
            let mut found = Found::default();
            visit::walk_module(&self.cx.modules[m].ast, &mut found);
            let spans = found.literals();
            self.cx.written_literals.insert(m, spans);
        }
        self.cx.written_literals[&m].contains(&span)
    }
}

/// What the walk of a module finds.
#[derive(Default)]
struct Found<'a> {
    /// The names whose elements are written.
    written: FxHashSet<&'a str>,
    /// The array literals, by what they are given to.
    given: Vec<(&'a str, &'a ast::Expr)>,
}

impl<'a> Found<'a> {
    /// The literals of the names written, with the array literals in them.
    fn literals(self) -> FxHashSet<Span> {
        let mut out = FxHashSet::default();
        let mut work: Vec<&ast::Expr> = (self.given.into_iter())
            .filter(|(n, _)| self.written.contains(n))
            .map(|(_, e)| e)
            .collect();
        while let Some(e) = work.pop() {
            if let E::Array(elems) = &strip_parens(e).kind {
                out.insert(strip_parens(e).span);
                work.extend(elems);
            }
        }
        out
    }

    fn give(&mut self, to: Option<&'a str>, value: &'a ast::Expr) {
        if let (Some(to), E::Array(_)) = (to, &strip_parens(value).kind) {
            self.given.push((to, value));
        }
    }

    /// `d[0] = …`: `d` is written.
    fn write(&mut self, target: &'a ast::Expr) {
        if let E::Index { object, .. } = &strip_parens(target).kind {
            self.written.extend(name_of(object));
        }
    }
}

/// The name an array is held by in `e`: a variable's, or the last member's (`this.items`), also of
/// an element of it (`rows[0]`).
fn name_of(e: &ast::Expr) -> Option<&str> {
    match &strip_parens(e).kind {
        E::Ident(n) => Some(&n.name),
        E::Member { prop, .. } => Some(&prop.name),
        E::Index { object, .. } => name_of(object),
        _ => None,
    }
}

impl<'a> Visit<'a> for Found<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) = &item.kind {
            for f in &c.fields {
                if let Some(init) = &f.default {
                    self.give(Some(&f.name.name), init);
                }
            }
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(n), Some(init)) = (&v.pattern.kind, &v.init) {
            self.give(Some(&n.name), init);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Assign { target, value, .. } => {
                self.write(target);
                self.give(name_of(target), value);
            }
            E::Update { target, .. } => self.write(target),
            E::Call { callee, .. } => {
                if let E::Member { object, prop, .. } = &strip_parens(callee).kind {
                    if WRITERS.contains(&prop.name.as_str()) {
                        self.written.extend(name_of(object));
                    }
                }
            }
            _ => {}
        }
    }
}
