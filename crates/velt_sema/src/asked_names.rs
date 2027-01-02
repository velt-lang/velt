//! The names that code asks for being there: in a condition, behind `!`, `||`, `??`, `&&` and `typeof`, beside
//! `undefined` or `null`, before `?.`. By the names alone, whatever they stand for.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E, StmtKind as S};
use velt_syntax::visit;

/// Finds the names a body asks for.
#[derive(Default)]
pub(crate) struct Asked {
    pub names: FxHashSet<String>,
    /// Where each is asked for.
    pub at: FxHashSet<Span>,
}

impl Asked {
    fn found(&mut self, i: &ast::Ident, at: Span) {
        self.names.insert(i.name.clone());
        self.at.insert(at);
    }

    /// The value of `e` is only asked for being there: a condition, what `!` negates.
    fn test(&mut self, e: &ast::Expr) {
        match &e.kind {
            E::Ident(i) => self.found(i, e.span),
            E::Paren(x) => self.test(x),
            E::Binary {
                op: B::And | B::Or,
                lhs,
                rhs,
            } => {
                self.test(lhs);
                self.test(rhs);
            }
            _ => {}
        }
    }

    fn name(&mut self, e: &ast::Expr) {
        match &e.kind {
            E::Ident(i) => self.found(i, e.span),
            E::Paren(x) => self.name(x),
            _ => {}
        }
    }
}

fn is_nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Lit(ast::Lit::Undefined | ast::Lit::Null) => true,
        E::Paren(x) => is_nothing(x),
        _ => false,
    }
}

impl<'a> visit::Visit<'a> for Asked {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            S::If { cond, .. } | S::While { cond, .. } | S::DoWhile { cond, .. } => self.test(cond),
            S::For { cond: Some(c), .. } => self.test(c),
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Cond { cond, .. } => self.test(cond),
            E::Unary { op, expr } => match op {
                ast::UnaryOp::Not => self.test(expr),
                ast::UnaryOp::TypeOf => self.name(expr),
                _ => {}
            },
            E::Binary { op, lhs, rhs } => match op {
                B::Or | B::Nullish => self.name(lhs),
                B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => {
                    if is_nothing(rhs) {
                        self.name(lhs);
                    }
                    if is_nothing(lhs) {
                        self.name(rhs);
                    }
                }
                _ => {}
            },
            E::Member {
                object,
                optional: true,
                ..
            }
            | E::Index {
                object,
                optional: true,
                ..
            } => self.name(object),
            E::Call {
                callee,
                optional: true,
                ..
            } => self.name(callee),
            E::Arrow { params, .. } => {
                for d in params.iter().filter_map(|p| p.default.as_ref()) {
                    visit::walk_expr(d, self);
                }
            }
            _ => {}
        }
    }
}

/// Does `e` make a new list, as far as its code shows: a call of a method that gives one?
pub(crate) fn makes_list(e: &ast::Expr) -> bool {
    let E::Call { callee, .. } = &e.kind else {
        return matches!(&e.kind, E::Paren(x) | E::NonNull(x) if makes_list(x));
    };
    let E::Member { object, prop, .. } = &callee.kind else {
        return false;
    };
    match prop.name.as_str() {
        "split" | "slice" | "splice" | "map" | "filter" | "concat" | "flat" | "flatMap"
        | "toSorted" | "toReversed" | "toSpliced" => true,
        "keys" | "values" => matches!(&object.kind, E::Ident(i) if i.name == "Object"),
        _ => false,
    }
}
