//! `const k = s as keyof typeof o;` whose every use is as a key: `o[k]`, `k in o`, a part of a
//! template literal or an operand of `+`, and, where the fields that each `o[k]` may read have one type, a comparison
//! with a string or a `switch` with a `default`.
//!
//! An assertion of a string to literals checks the string where it is made (`literal_union_cast`)
//! and stops the program on one that is none of them, where TypeScript code goes on to
//! `const v = o[k]; if (v === undefined) …`. Such a `const` holds the string itself, and each
//! `o[k]` is checked as `o[k as keyof typeof o]` is (`key_casts`). Any other use (a call, a
//! closure's result, an array) needs the literal, and keeps the check at the declaration.

use std::rc::Rc;

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as A};
use velt_syntax::visit::{walk_stmt, Visit};

use super::callback::synth;
use super::kept_casts::{is_name, unparen, Uses};
use super::key_casts::{text_of, Source};
use super::method_value::is_path;
use crate::body::FnCx;
use crate::hir;

impl FnCx<'_, '_> {
    /// Declares `v` as a `const` that holds its string (module docs); `false`, with nothing done,
    /// for any other declaration.
    pub(crate) fn key_const_decl(
        &mut self,
        v: &ast::VarDecl,
        span: Span,
        rest: &[ast::Stmt],
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let (ast::PatternKind::Ident(name), Some(init), None) = (&v.pattern.kind, &v.init, &v.ty)
        else {
            return false;
        };
        let A::Cast { expr: inner, ty } = &unparen(init).kind else {
            return false;
        };
        let literal = matches!(unparen(inner).kind, A::Lit(_));
        if v.kind != ast::VarKind::Const || super::member::is_as_const(ty) || literal {
            return false;
        }
        let Some(objects) = key_uses(&name.name, rest) else {
            return false;
        };
        let diags = self.cx.diags.len();
        let target = self.resolve(ty);
        self.cx.diags.truncate(diags);
        let Some(keys) = self.string_literals(target).filter(|ks| !ks.is_empty()) else {
            return false;
        };
        if !objects
            .iter()
            .all(|&(o, one)| self.reads_with(o, one, &keys))
        {
            return false;
        }
        let from = match is_path(inner) {
            true => self.peek_ty(inner),
            false => self.trial_type(inner),
        };
        let init = match from.and_then(|t| self.key_source(t, &keys)) {
            Some(Source::Text) => (**inner).clone(),
            Some(Source::Converted) => text_of((**inner).clone(), init.span),
            None => return false,
        };
        let kind = ast::StmtKind::Var(Box::new(ast::VarDecl {
            init: Some(init),
            ..v.clone()
        }));
        self.stmt(&ast::Stmt { kind, span }, out);
        if let Some(l) = self.declared_local(&name.name) {
            self.f.key_consts.insert(l, Rc::new((**ty).clone()));
        }
        true
    }

    /// Are `keys` fields of `object`, a path, with one type if `one` asks for it?
    fn reads_with(&mut self, object: &ast::Expr, one: bool, keys: &[String]) -> bool {
        if !is_path(object) {
            return false;
        }
        let Some(t) = self.peek_ty(object) else {
            return false;
        };
        if let Some((k, _)) = self.record_args(t) {
            return (self.record_keys(k)).is_none_or(|ks| keys.iter().all(|k| ks.contains(k)));
        }
        let fields: Option<Vec<_>> = (keys.iter())
            .map(|k| self.field_of(t, k).map(|(_, f)| f))
            .collect();
        fields.is_some_and(|fs| !one || fs.iter().all(|f| *f == fs[0]))
    }

    /// The type that `index`, the name of such a `const`, is asserted to.
    pub(super) fn key_const(&self, index: &ast::Expr) -> Option<&Rc<ast::TypeExpr>> {
        let A::Ident(id) = &unparen(index).kind else {
            return None;
        };
        if self.f.key_consts.is_empty() && self.outer.iter().all(|f| f.key_consts.is_empty()) {
            return None;
        }
        match self.declared_local(&id.name) {
            Some(l) => self.f.key_consts.get(&l),
            // Captured where it is read.
            None => (self.outer.iter().rev())
                .find_map(|f| crate::body::locals::frame_lookup(f, &id.name).map(|l| (f, l)))
                .and_then(|(f, l)| f.key_consts.get(&l)),
        }
    }

    /// `k as K` for the key `k` of `object[k]`, one of those `const`s; `None` for any other, and
    /// where any string is a key.
    pub(super) fn key_const_index(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
    ) -> Option<ast::Expr> {
        let ty = self.key_const(index)?.clone();
        let t = self.peek_ty(object)?;
        if let Some((k, _)) = self.record_args(t) {
            self.record_keys(k)?;
        }
        let kind = A::Cast {
            expr: Box::new(unparen(index).clone()),
            ty: Box::new((*ty).clone()),
        };
        Some(synth(kind, index.span))
    }
}

/// The objects that the uses of `name` in `rest` read by it, each with whether its fields must
/// have one type; `None` when a use needs more than the string, or there is no such object.
fn key_uses<'a>(name: &str, rest: &'a [ast::Stmt]) -> Option<Vec<(&'a ast::Expr, bool)>> {
    let mut u = KeyUses {
        name,
        as_key: vec![],
        objects: vec![],
        compared: false,
        given_up: false,
    };
    let mut uses = Uses(name, vec![]);
    for s in rest {
        walk_stmt(s, &mut u);
        walk_stmt(s, &mut uses);
    }
    let all = uses.1.iter().all(|at| u.as_key.contains(at));
    let one = u.compared;
    (all && !u.given_up && !u.objects.is_empty())
        .then(|| u.objects.into_iter().map(|o| (o, one)).collect())
}

struct KeyUses<'n, 'a> {
    name: &'n str,
    /// The uses that take the string.
    as_key: Vec<Span>,
    /// The objects read or written by it.
    objects: Vec<&'a ast::Expr>,
    /// The key is compared, which narrows it to a field of another type in TypeScript.
    compared: bool,
    given_up: bool,
}

impl KeyUses<'_, '_> {
    /// Counts `e` when it is the name.
    fn takes(&mut self, e: &ast::Expr) -> bool {
        let is = is_name(e, self.name);
        if is {
            self.as_key.push(unparen(e).span);
        }
        is
    }
}

impl<'a> Visit<'a> for KeyUses<'_, 'a> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::Switch {
            discriminant,
            cases,
        } = &s.kind
        {
            if cases.iter().any(|c| c.test.is_none()) && self.takes(discriminant) {
                self.compared = true;
            }
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if matches!(&v.pattern.kind, ast::PatternKind::Ident(i) if i.name == self.name) {
            self.given_up = true;
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        let text = |e: &ast::Expr| matches!(unparen(e).kind, A::Lit(ast::Lit::Str(_)));
        match &e.kind {
            A::Index {
                object,
                index,
                optional: false,
                more,
            } if more.is_empty() => {
                if self.takes(index) {
                    self.objects.push(object);
                }
            }
            A::Unary {
                op: ast::UnaryOp::Delete,
                expr,
            } => {
                let mut uses = Uses(self.name, vec![]);
                velt_syntax::visit::walk_expr(expr, &mut uses);
                self.given_up |= !uses.1.is_empty();
            }
            A::Binary {
                op: B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq,
                lhs,
                rhs,
            } => {
                for (a, b) in [(lhs, rhs), (rhs, lhs)] {
                    if text(b) && self.takes(a) {
                        self.compared = true;
                    }
                }
            }
            A::Binary { op: B::In, lhs, .. } => {
                self.takes(lhs);
            }
            A::Binary {
                op: B::Add,
                lhs,
                rhs,
            } => {
                self.takes(lhs);
                self.takes(rhs);
            }
            A::Template { exprs, .. } => {
                for x in exprs {
                    self.takes(x);
                }
            }
            _ => {}
        }
    }
}
