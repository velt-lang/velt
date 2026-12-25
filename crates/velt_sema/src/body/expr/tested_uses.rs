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
}

impl Uses {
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
        // A copy of it, which is asked for itself.
        if let (ast::PatternKind::Ident(_), None, Some(e)) = (&v.pattern.kind, &v.ty, &v.init) {
            self.is_fine(e);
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
            E::Member { object, .. } => self.is_fine(object),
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
    /// literal, copies it or asks for a member of it (module docs)?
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
        let only = !uses.goes_on.contains(name);
        self.outer.first_mut().unwrap_or(&mut self.f).tested.goes_on = Some(uses.goes_on);
        only
    }
}
