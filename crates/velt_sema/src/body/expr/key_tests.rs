//! Which reads by an asserted key (`o[s as keyof typeof o]`, `key_casts`) keep the `undefined` of
//! a string that is no key: those the program tests, as TypeScript code that looks a name up
//! does although the read's type has no `undefined`.
//!
//! - the operand of `??`, `||`, `&&`, `!`, `typeof`, `instanceof`, `===`, a condition, the object
//!   of `?.`, a part of a template literal, an argument of `String` and of `console`'s methods;
//!   of a number or a string, an operand of `<` and the like;
//! - the value of a `const` or `let` without a written type whose every use is such a test or is
//!   reached only when one found a value (`const v = o[k]; if (!v) return; v.n`; `kept_casts`).
//!
//! Elsewhere the read is a `V`: with a `V | undefined` there, an array literal, a call's type
//! arguments or a function's inferred result would take the `undefined` into their types, and
//! refuse programs that TypeScript takes.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as A};

use super::kept_casts::{guards, tested_operand, unparen};
use crate::body::FnCx;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// Records the element reads that `e` tests.
    pub(super) fn note_tested_reads(&mut self, e: &ast::Expr) {
        for t in tested_operand(e).into_iter().chain(takes_undefined(e)) {
            self.note_tested_read(t);
        }
        if let A::Binary {
            op: B::Lt | B::LtEq | B::Gt | B::GtEq,
            lhs,
            rhs,
        } = &e.kind
        {
            for t in [lhs, rhs].map(|t| unparen(t)) {
                if self.is_cast_read(t) {
                    self.f.ordered_reads.insert(t.span);
                }
            }
        }
    }

    /// Records `e`, a tested operand or a condition, when it is an element read.
    pub(crate) fn note_tested_read(&mut self, e: &ast::Expr) {
        let e = unparen(e);
        if self.is_cast_read(e) {
            self.f.tested_reads.insert(e.span);
        }
    }

    /// Records the element read that `v` declares its name from, when every use of the name in
    /// `rest` takes an `undefined` (module docs).
    pub(crate) fn note_tested_init(&mut self, v: &ast::VarDecl, rest: &[ast::Stmt]) {
        let (ast::PatternKind::Ident(name), Some(init), None) = (&v.pattern.kind, &v.init, &v.ty)
        else {
            return;
        };
        let init = unparen(init);
        if matches!(v.kind, ast::VarKind::Const | ast::VarKind::Let)
            && self.is_cast_read(init)
            && guards(v, &name.name, rest, true).holds()
        {
            self.f.tested_reads.insert(init.span);
        }
    }

    /// Is `e` a read `o[s as K]`, or `o[k]` of a `k` that `key_consts` has?
    fn is_cast_read(&self, e: &ast::Expr) -> bool {
        let A::Index { index, .. } = &e.kind else {
            return false;
        };
        match &unparen(index).kind {
            A::Cast { .. } => true,
            A::Ident(_) => self.key_const(index).is_some(),
            _ => false,
        }
    }

    /// Does the read at `span` of fields of type `v`, where `exp` is expected, keep the
    /// `undefined` of a missing key?
    pub(super) fn keeps_undefined(&self, exp: Option<TyId>, v: TyId, span: Span) -> bool {
        let undefined = |t: TyId| {
            let nothing = self.cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined());
            nothing || self.cx.dynamic(t).is_some()
        };
        let orders = v == self.cx.ty.f64 || v == self.cx.ty.str_;
        undefined(v)
            || exp.is_some_and(undefined)
            || self.f.tested_reads.contains(&span)
            || orders && self.f.ordered_reads.contains(&span)
    }
}

/// The operands of `e` that may be `undefined`, besides those it tests for one
/// (`tested_operand`).
pub(super) fn takes_undefined(e: &ast::Expr) -> Vec<&ast::Expr> {
    // `typeof x === "string"` is checked as one test.
    let compared = |e| type_of(e).unwrap_or(e);
    match &e.kind {
        A::Unary {
            op: ast::UnaryOp::TypeOf,
            expr,
        } => vec![expr],
        A::Binary {
            op: B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq,
            lhs,
            rhs,
        } => vec![compared(lhs), compared(rhs)],
        A::InstanceOf { expr, .. } => vec![expr],
        A::Template { exprs, .. } => exprs.iter().collect(),
        A::Member {
            object,
            optional: true,
            ..
        }
        | A::Index {
            object,
            optional: true,
            ..
        }
        | A::Call {
            callee: object,
            optional: true,
            ..
        } => vec![object],
        A::Call { callee, args, .. } if shows(callee) || is_array(callee) => args.iter().collect(),
        _ => vec![],
    }
}

/// `x` of `typeof x`.
fn type_of(e: &ast::Expr) -> Option<&ast::Expr> {
    match &unparen(e).kind {
        A::Unary {
            op: ast::UnaryOp::TypeOf,
            expr,
        } => Some(expr),
        _ => None,
    }
}

/// Is `callee` `Array.isArray`?
fn is_array(callee: &ast::Expr) -> bool {
    let array = |e: &ast::Expr| matches!(&e.kind, A::Ident(i) if i.name == "Array");
    matches!(&callee.kind, A::Member { object, prop, .. } if prop.name == "isArray" && array(object))
}

/// Is `callee` `String` or a method of `console`?
fn shows(callee: &ast::Expr) -> bool {
    let named = |e: &ast::Expr, name: &str| matches!(&e.kind, A::Ident(i) if i.name == name);
    match &callee.kind {
        A::Member { object, .. } => named(object, "console"),
        _ => named(callee, "String"),
    }
}

/// Does `e` hold only when the value that `is` finds is none of the nothings: `typeof x ===
/// "number"`, `x instanceof C`, `Array.isArray(x)`?
pub(super) fn finds_value(e: &ast::Expr, is: impl Fn(&ast::Expr) -> bool) -> bool {
    match &unparen(e).kind {
        A::Binary {
            op: B::Eq | B::StrictEq,
            lhs,
            rhs,
        } => [(lhs, rhs), (rhs, lhs)].iter().any(|(t, name)| {
            let of = type_of(t).is_some_and(&is);
            of && matches!(&unparen(name).kind, A::Lit(ast::Lit::Str(s)) if s != "undefined")
        }),
        A::InstanceOf { expr, .. } => is(expr),
        A::Call { callee, args, .. } => is_array(callee) && args.first().is_some_and(is),
        _ => false,
    }
}
