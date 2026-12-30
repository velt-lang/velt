//! Which reads by an asserted key (`o[s as keyof typeof o]`, `key_casts`) keep the `undefined` of
//! a string that is no key, although TypeScript types them without one.
//!
//! One rule: a read keeps it, and so does a variable declared from one (`const v = o[k]`,
//! `Frame::key_locals`), except where a type would be made from the read's: an element of an
//! array literal, a property of an object literal, an argument whose parameter's type says
//! nothing (`id(v)`), the result of a function without a written one, `await`, `yield`, the
//! right side of `&&`, the key of an element, and the object whose field a write changes. There a `V | undefined` would go into types the program doesn't write and
//! refuse what TypeScript takes, so the read is a `V` and a missing key throws. The value itself
//! throws where it is used as a `V`: as an open record's missing value does (`record_present`).
//!
//! A body that doesn't check so (a union that only its own members' tests narrow) is checked
//! again with such reads and variables as a `V` ([`KeyBodies`]), so no program is refused for
//! an `undefined` it doesn't write.
//!
//! Where another type than the read's is expected, that type decides, unless the program tests
//! the read (`if (o[k])`, `o[k] ?? d`, `typeof o[k]`) or computes with it (`o[k] + 1` is `NaN`).
//! `keys.map((k) => o[k]).filter((x) => x !== undefined)` keeps the `undefined` until the filter.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as A};

use super::kept_casts::{is_name, tested_operand, unparen};
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, TyId};

/// How the program uses a read (`FnCx::key_uses`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyUse {
    /// Tested, or shown: it keeps the `undefined`.
    Tested,
    /// An operand of an arithmetic or ordering operator: so does a number or a string.
    Operand,
    /// A type is made from it.
    Inferred,
}

/// The bodies checked with reads that keep an `undefined` no test or type asks for.
#[derive(Clone, Default)]
pub struct KeyBodies {
    used: FxHashSet<DefId>,
    /// Those that don't check so: their reads are a `V` there.
    plain: FxHashSet<DefId>,
}

impl KeyBodies {
    /// Forgets the body `def`, which was edited.
    pub(crate) fn forget(&mut self, def: DefId) {
        self.used.remove(&def);
        self.plain.remove(&def);
    }
}

/// Whether `def`'s body, whose last check reported errors when `failed`, is checked again with
/// its reads by an asserted key as their `V` ([`KeyBodies`]).
pub(crate) fn decide(cx: &mut Ctx, def: DefId, failed: bool) -> bool {
    let bodies = &mut cx.key_bodies;
    bodies.used.remove(&def) && failed && bodies.plain.insert(def)
}

#[cfg(test)]
impl crate::units::codec::unit::Fresh for KeyBodies {
    fn shape(&self) -> String {
        (self.used.len() + self.plain.len()).to_string()
    }
}

/// How the body being checked takes such reads.
#[derive(Default)]
pub struct KeyBody {
    def: Option<DefId>,
    plain: bool,
    /// A body of std, which has no such read: nothing is noted (its expressions are most of
    /// those a check of a small program visits).
    none: bool,
}

impl FnCx<'_, '_> {
    /// Checking the body of `def`, a function or a constant.
    pub(crate) fn key_body_of(&mut self, def: DefId) {
        let none = self.cx.scopes[self.module].is_std;
        self.key_body = KeyBody {
            def: Some(def),
            plain: none || self.cx.key_bodies.plain.contains(&def),
            none,
        };
    }

    /// Records how `e` uses the reads by an asserted key that are its operands.
    pub(super) fn note_key_uses(&mut self, e: &ast::Expr, exp: Option<TyId>) {
        if self.key_body.none {
            return;
        }
        for t in tested_operand(e).into_iter().chain(shown(e)) {
            self.note_key_use(t, KeyUse::Tested);
        }
        if let A::Call { callee, args, .. } = &e.kind {
            if let Some(result) = filtered_result(callee, args) {
                self.note_key_use(result, KeyUse::Tested);
            }
        }
        match &e.kind {
            A::Binary { op, lhs, rhs } if computes(*op) => {
                self.note_key_use(lhs, KeyUse::Operand);
                self.note_key_use(rhs, KeyUse::Operand);
            }
            A::Binary {
                op: B::And, rhs, ..
            } => self.note_key_use(rhs, KeyUse::Inferred),
            // Its own type is the right side's hint, no type that the program writes.
            A::Binary {
                op: B::Nullish | B::Or,
                rhs,
                ..
            } if exp.is_none() => self.note_key_use(rhs, KeyUse::Tested),
            // The object that `in` tests is one.
            A::Binary { op: B::In, rhs, .. } => self.note_key_use(rhs, KeyUse::Inferred),
            A::Index { index, .. } => self.note_key_use(index, KeyUse::Inferred),
            A::Array(elems) => self.note_inferred(elems),
            A::Call { args, .. } | A::New { args, .. } => self.note_inferred(args),
            A::Object(props) => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(_, v) => self.note_key_use(v, KeyUse::Inferred),
                        ast::ObjectProp::Shorthand(n) => self.note_local_use(n, KeyUse::Inferred),
                        _ => {}
                    }
                }
            }
            A::Arrow {
                ret: None,
                body: ast::ArrowBody::Expr(b),
                ..
            } => self.note_key_use(b, KeyUse::Inferred),
            A::Await(x) => self.note_key_use(x, KeyUse::Inferred),
            A::Yield { arg: Some(x), .. } => self.note_key_use(x, KeyUse::Inferred),
            _ => {}
        }
    }

    /// Records the object of a write's `target`, whose element, field or setter it is.
    pub(super) fn note_target_use(&mut self, target: &ast::Expr) {
        if let A::Index { object, .. } | A::Member { object, .. } = &unparen(target).kind {
            self.note_key_use(object, KeyUse::Inferred);
        }
        if let A::Index { index, .. } = &unparen(target).kind {
            self.note_key_use(index, KeyUse::Inferred);
        }
    }

    fn note_inferred(&mut self, es: &[ast::Expr]) {
        for e in es {
            self.note_key_use(e, KeyUse::Inferred);
        }
    }

    /// Records the statement `s`: the value a function without a written result type returns,
    /// and that a `switch` tests, whose `default` takes a missing one.
    pub(crate) fn note_stmt_key_uses(&mut self, s: &ast::Stmt) {
        match &s.kind {
            ast::StmtKind::Return(Some(e)) if self.f.ret.is_none() => {
                self.note_key_use(e, KeyUse::Inferred);
            }
            // A variable that a closure assigns has the one type `V`, and `...rest` is made
            // from the value's fields.
            ast::StmtKind::Var(v) if v.ty.is_none() && v.init.is_some() => {
                let (pattern, Some(e)) = (&v.pattern, &v.init) else {
                    return;
                };
                let one_type = match &pattern.kind {
                    ast::PatternKind::Ident(n) => self.f.closure_assigned.contains_key(&n.name),
                    ast::PatternKind::Object { rest, .. } => rest.is_some(),
                    _ => false,
                };
                if one_type {
                    self.note_key_use(e, KeyUse::Inferred);
                }
            }
            ast::StmtKind::Switch {
                discriminant,
                cases,
            } => {
                let used = match cases.iter().any(|c| c.test.is_none()) {
                    true => KeyUse::Tested,
                    false => KeyUse::Inferred,
                };
                self.note_key_use(discriminant, used);
            }
            _ => {}
        }
    }

    /// Records that the reads that `e` may be are used as `used`. The first use noted counts:
    /// the one of the expression around `e`.
    pub(crate) fn note_key_use(&mut self, e: &ast::Expr, used: KeyUse) {
        if self.key_body.none {
            return;
        }
        let e = unparen(e);
        match &e.kind {
            A::Cond { then, els, .. } => {
                self.note_key_use(then, used);
                self.note_key_use(els, used);
            }
            A::Binary {
                op: B::Nullish | B::Or | B::And,
                rhs,
                ..
            } => self.note_key_use(rhs, used),
            A::Ident(id) => self.note_local_use(id, used),
            A::Index { .. } if self.is_cast_read(e) => {
                self.key_uses.entry(e.span).or_insert(used);
            }
            _ => {}
        }
    }

    fn note_local_use(&mut self, id: &ast::Ident, used: KeyUse) {
        if self.has_key_locals() && self.is_local_name(&id.name) {
            self.key_uses.entry(id.span).or_insert(used);
        }
    }

    fn has_key_locals(&self) -> bool {
        !self.f.key_locals.is_empty() || self.outer.iter().any(|f| !f.key_locals.is_empty())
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
    pub(super) fn keeps_undefined(&mut self, exp: Option<TyId>, v: TyId, span: Span) -> bool {
        if self.takes_missing(v) || exp.is_some_and(|t| self.takes_missing(t)) {
            return true;
        }
        match self.key_uses.get(&span) {
            Some(KeyUse::Tested) => true,
            Some(KeyUse::Operand) => v == self.cx.ty.f64 || v == self.cx.ty.str_,
            Some(KeyUse::Inferred) => false,
            None => {
                let keeps = exp.is_none() && !self.key_body.plain;
                if let (true, Some(d)) = (keeps, self.key_body.def) {
                    self.cx.key_bodies.used.insert(d);
                }
                keeps
            }
        }
    }

    fn takes_missing(&self, t: TyId) -> bool {
        let nothing = self.cx.ty.nothing_of(t).is_some_and(|n| n.has_undefined());
        nothing || self.cx.dynamic(t).is_some()
    }

    /// `h`, a read of a local where `exp` is expected: as its `V` when it was declared from a
    /// read by an asserted key and is used where such a read is one.
    pub(crate) fn key_local_read(&mut self, h: hir::Expr, exp: Option<TyId>) -> hir::Expr {
        if !self.f.key_reads.contains_key(&h.span) {
            return h;
        }
        let Some(v) = self.trusted_value(&h) else {
            return h;
        };
        let span = h.span;
        match self.keeps_undefined(exp, v, span) {
            true => h,
            false => (self.key_read_present(h, None, span)).unwrap_or_else(|h| h),
        }
    }

    /// `h`, the value of `e`: `a ?? o[k]` and `a || o[k]` are missing where the read is, so
    /// they are such a read themselves.
    pub(super) fn note_key_alternative(&mut self, e: &ast::Expr, h: &hir::Expr) {
        let A::Binary {
            op: B::Nullish | B::Or,
            rhs,
            ..
        } = &e.kind
        else {
            return;
        };
        let undefined = self.cx.ty.nothing_of(h.ty) == Some(hir::Nothing::Undefined);
        let read = self.f.key_reads.get(&unparen(rhs).span).cloned();
        if let (true, Some(of), Some(v)) = (undefined, read, self.cx.ty.core(h.ty)) {
            self.f.record_reads.insert(h.span, v);
            self.f.key_reads.insert(h.span, of);
        }
    }
}

/// Is `op` an operator whose operands `record_operand` or `record_ordering` reads?
fn computes(op: B) -> bool {
    !matches!(
        op,
        B::And | B::Or | B::Nullish | B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq | B::In
    )
}

/// The operands of `e` that may be `undefined`, besides those it tests for one
/// (`tested_operand`).
fn shown(e: &ast::Expr) -> Vec<&ast::Expr> {
    // `typeof x === "string"` is checked as one test.
    let compared = |e| type_of(e).unwrap_or(e);
    match &e.kind {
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
        A::Call { callee, args, .. } if shows(callee) => args.iter().collect(),
        _ => type_of(e).into_iter().collect(),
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

/// Is `callee` `String`, `Array.isArray` or a method of `console`, which take any value?
fn shows(callee: &ast::Expr) -> bool {
    match &callee.kind {
        A::Member { object, prop, .. } => {
            is_name(object, "console") || prop.name == "isArray" && is_name(object, "Array")
        }
        _ => is_name(callee, "String"),
    }
}

/// `o[x]` of `keys.map((x) => o[x]).filter((y) => y !== undefined)` (`callee` and `args` are the
/// `filter` call's): the filter's result has no `undefined`.
fn filtered_result<'e>(callee: &'e ast::Expr, args: &[ast::Expr]) -> Option<&'e ast::Expr> {
    let A::Member { object, prop, .. } = &callee.kind else {
        return None;
    };
    let ([test], "filter") = (args, prop.name.as_str()) else {
        return None;
    };
    let A::Call { callee, args, .. } = &unparen(object).kind else {
        return None;
    };
    let maps = matches!(&callee.kind, A::Member { prop, .. } if prop.name == "map");
    let ([mapped], true, true) = (args.as_slice(), maps, drops_undefined(test)) else {
        return None;
    };
    match &mapped.kind {
        A::Arrow {
            ret: None,
            body: ast::ArrowBody::Expr(b),
            ..
        } => Some(b),
        _ => None,
    }
}

/// Is `test` `(y) => y !== undefined` or `(y) => y != null`?
fn drops_undefined(test: &ast::Expr) -> bool {
    let A::Arrow {
        params,
        body: ast::ArrowBody::Expr(b),
        ..
    } = &test.kind
    else {
        return false;
    };
    let A::Binary { op, lhs, rhs } = &unparen(b).kind else {
        return false;
    };
    let nothing = |e: &ast::Expr| match &unparen(e).kind {
        A::Lit(ast::Lit::Undefined) => matches!(op, B::NotEq | B::StrictNotEq),
        A::Lit(ast::Lit::Null) => *op == B::NotEq,
        _ => false,
    };
    let name = |e: &ast::Expr| match (params.as_slice(), &unparen(e).kind) {
        ([p], A::Ident(id)) => p.pattern.is_none() && p.name.name == id.name,
        _ => false,
    };
    name(lhs) && nothing(rhs) || name(rhs) && nothing(lhs)
}
