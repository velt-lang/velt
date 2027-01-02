//! A loop that uses a `const` of an `x || a` (`x: T`, `a: any`; any_cases.rs). Which case it is
//! in doesn't change in the loop, so it is tested before it: when each such `const` in the loop
//! holds its `T`, the loop runs with them of that type, as if `a` had been converted, and else
//! the loop whose every use tells the cases apart. A test per use is cheap itself, but the
//! other case beside it calls code that may change anything, which keeps the rest of the loop
//! (another `any` it is bounded by) from being taken out of it.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, StmtKind as A};
use velt_syntax::visit::{walk_stmt, Visit};

use super::locals::frame_lookup;
use super::FnCx;
use crate::hir::{self, LocalId};

/// How many loops in one another are made twice.
const DEEPEST: usize = 2;

impl FnCx<'_, '_> {
    /// The loop `s` made twice (module docs); `false`: it uses no such `const`, or not all of it
    /// takes a `T`.
    pub(super) fn loop_by_case(
        &mut self,
        s: &ast::Stmt,
        label: Option<&ast::Ident>,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        if self.f.typed_cases.is_empty() || self.any_uses.split_loops.len() >= DEEPEST {
            return false;
        }
        // Noted beside the expressions whose operands convert (any_fallback.rs): no expression
        // or statement is empty.
        let at = Span::new(s.span.file, s.span.lo, s.span.lo);
        if self.any_uses.decided.contains(&at) {
            return false;
        }
        let mut names = Names::default();
        walk_stmt(s, &mut names);
        let mut consts: Vec<(&str, LocalId, LocalId)> = vec![];
        for name in names.0 {
            let Some(l) = frame_lookup(&self.f, name) else {
                continue;
            };
            let split = self.any_uses.split_loops.iter().flatten().any(|s| *s == l);
            let known = consts.iter().any(|(n, ..)| *n == name);
            if let Some(&(case, _)) = self.f.typed_cases.get(&l).filter(|_| !split && !known) {
                consts.push((name, l, case));
            }
        }
        if consts.is_empty() {
            return false;
        }
        let body = match label {
            Some(label) => ast::Stmt {
                kind: A::Labeled {
                    label: label.clone(),
                    body: Box::new(s.clone()),
                },
                span: s.span,
            },
            None => s.clone(),
        };
        let expr = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: at,
        };
        let ident = |name: String| ast::Ident { name, span: at };
        self.push_scope();
        let mut typed = vec![];
        let mut cond: Option<ast::Expr> = None;
        for (i, (name, _, case)) in consts.iter().enumerate() {
            let held = format!("<case {}.{i}>", self.any_uses.split_loops.len());
            let scope = self.f.scopes.last_mut().expect("ICE: a scope was pushed");
            scope.names.insert(held.clone(), *case);
            let test = expr(E::Binary {
                op: ast::BinaryOp::StrictNotEq,
                lhs: Box::new(expr(E::Ident(ident(held.clone())))),
                rhs: Box::new(expr(E::Lit(ast::Lit::Null))),
            });
            cond = Some(match cond.take() {
                None => test,
                Some(c) => expr(E::Binary {
                    op: ast::BinaryOp::And,
                    lhs: Box::new(c),
                    rhs: Box::new(test),
                }),
            });
            let decl = ast::VarDecl {
                kind: ast::VarKind::Const,
                pattern: ast::Pattern {
                    id: ast::NodeId(u32::MAX),
                    kind: ast::PatternKind::Ident(ident(name.to_string())),
                    span: at,
                },
                ty: None,
                init: Some(expr(E::Ident(ident(held)))),
                span: at,
                c_const: false,
                c_global: None,
            };
            typed.push(ast::Stmt {
                kind: A::Var(Box::new(decl)),
                span: at,
            });
        }
        typed.push(body.clone());
        let block = |stmts| ast::Block {
            stmts,
            span: s.span,
        };
        let by_case = ast::Stmt {
            kind: A::If {
                cond: Box::new(cond.expect("ICE: a loop with a const")),
                then: block(typed),
                els: Some(Box::new(ast::Stmt {
                    kind: A::Block(block(vec![body])),
                    span: s.span,
                })),
            },
            span: s.span,
        };
        let split = consts.iter().map(|(_, l, _)| *l).collect();
        self.any_uses.split_loops.push(split);
        let errors = self.cx.diags.len();
        self.stmt(&by_case, out);
        // Not all of it takes a `T`, or it has an error of its own: made once then.
        if self.cx.diags[errors..].iter().any(|d| d.is_error()) {
            self.any_uses.found.push(at);
        }
        self.any_uses.split_loops.pop();
        self.pop_scope();
        true
    }
}

/// The names a statement reads.
#[derive(Default)]
struct Names<'a>(Vec<&'a str>);

impl<'a> Visit<'a> for Names<'a> {
    fn expr(&mut self, e: &'a ast::Expr) {
        if let E::Ident(id) = &e.kind {
            self.0.push(&id.name);
        }
    }
}
