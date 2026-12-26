//! Which variables of a function are only shown, compared or asked for a member (`tested_uses`): a
//! `const` of a place that a test left some members of a union in holds what is there now
//! (`checked_copies::copy_init`), with the place's whole type. Where its value goes on through
//! another expression (`w ?? "o"`, `[w]`, `d = w`, an argument), that type would go on with it, and
//! the program was written for the tested one: such a `const` is checked where it is declared.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::{ast, visit};

use crate::body::FnCx;

/// Finds the names used in any other way.
#[derive(Default)]
struct Uses {
    /// The uses that are fine, noted at the expression around each.
    fine: FxHashSet<Span>,
    goes_on: FxHashSet<String>,
    /// `const x = w`, as `(w, x)`: `w` goes on where `x` does.
    copies: Vec<(String, String)>,
}

impl Uses {
    fn goes(&mut self, e: &ast::Expr) {
        if let ast::ExprKind::Ident(i) = &e.kind {
            self.goes_on.insert(i.name.clone());
        }
    }

    /// The names whose value goes on, themselves or through a copy.
    fn close(mut self) -> FxHashSet<String> {
        loop {
            let copies = std::mem::take(&mut self.copies);
            let (gone, rest): (Vec<_>, Vec<_>) =
                (copies.into_iter()).partition(|(_, x)| self.goes_on.contains(x));
            if gone.is_empty() {
                return self.goes_on;
            }
            self.goes_on.extend(gone.into_iter().map(|(w, _)| w));
            self.copies = rest;
        }
    }

    fn is_fine(&mut self, e: &ast::Expr) {
        if let ast::ExprKind::Ident(_) = &e.kind {
            self.fine.insert(e.span);
        }
    }
}

/// Is `e` a text whose `+` converts the other side as it is, or a literal to compare with?
fn is_literal(e: &ast::Expr) -> bool {
    matches!(e.kind, ast::ExprKind::Lit(_))
}

impl<'a> visit::Visit<'a> for Uses {
    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (ast::PatternKind::Ident(x), None, Some(e)) = (&v.pattern.kind, &v.ty, &v.init) {
            if let ast::ExprKind::Ident(w) = &e.kind {
                self.copies.push((w.name.clone(), x.name.clone()));
                self.is_fine(e);
            }
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        // `switch (typeof w)`: its cases are the types the test left.
        if let ast::StmtKind::Switch { discriminant, .. } = &s.kind {
            if let ast::ExprKind::Unary { expr, .. } = &discriminant.kind {
                self.goes(expr);
            }
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::{BinaryOp as B, ExprKind as E};
        match &e.kind {
            E::Ident(i) if !self.fine.contains(&e.span) => _ = self.goes_on.insert(i.name.clone()),
            E::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(i) = p {
                        self.goes_on.insert(i.name.clone());
                    }
                }
            }
            // Not walked as the other expressions are.
            E::Arrow { params, .. } => {
                for d in params.iter().filter_map(|p| p.default.as_ref()) {
                    visit::walk_expr(d, self);
                }
            }
            E::Template { exprs, .. } => exprs.iter().for_each(|x| self.is_fine(x)),
            E::Unary {
                op: ast::UnaryOp::TypeOf,
                expr,
            } => self.is_fine(expr),
            E::Binary { op, lhs, rhs } => {
                let text =
                    |x: &ast::Expr| matches!(x.kind, E::Lit(ast::Lit::Str(_)) | E::Template { .. });
                let fine = match op {
                    B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => {
                        is_literal(lhs) || is_literal(rhs)
                    }
                    B::Add => text(lhs) || text(rhs),
                    _ => false,
                };
                if fine {
                    self.is_fine(lhs);
                    self.is_fine(rhs);
                }
            }
            // `w?.m` is no check of what `w` is.
            E::Member {
                object,
                optional: false,
                ..
            } => self.is_fine(object),
            E::Call { callee, args, .. } => {
                let logs = matches!(&callee.kind, E::Member { object, .. }
                    if matches!(&object.kind, E::Ident(i) if i.name == "console"));
                if logs {
                    args.iter().for_each(|a| self.is_fine(a));
                }
            }
            _ => {}
        }
    }
}

impl FnCx<'_, '_> {
    /// Is every use of the names `name` of this function one that shows it, compares it with a
    /// literal, asks for a member of it (not `?.`) or copies it to such a name (module docs)?
    pub(in crate::body) fn only_shown_or_asked(&mut self, name: &str) -> bool {
        // Once for a function and the closures in it.
        let known =
            |f: &crate::body::frame::Frame| f.tested.goes_on.as_ref().map(|l| l.contains(name));
        if let Some(goes_on) = known(self.outer.first().unwrap_or(&self.f)) {
            return !goes_on;
        }
        let mut uses = Uses::default();
        if !self.walk_body(&mut uses) {
            return false;
        }
        let goes_on = uses.close();
        let only = !goes_on.contains(name);
        self.outer.first_mut().unwrap_or(&mut self.f).tested.goes_on = Some(goes_on);
        only
    }
}
