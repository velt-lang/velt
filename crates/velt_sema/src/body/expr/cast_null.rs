//! A `null` in a value held as `any` that is cast to `T | undefined` (#5572):
//! `held.parent as Node | undefined`. TypeScript lets it through, and Node goes on with the
//! `null`. A `T | undefined` holds no `null`, so the cast gives `undefined`, which is as falsy,
//! `== null` and without members.
//!
//! A variable the cast initializes (or is assigned to) stays the `null` it is in Node where the
//! program can tell the two apart: next to it, in the same scope, a hidden `v#null` says whether
//! the value was `null`, and `v === null`, `v === undefined`, `typeof v` and `v` as an `any` (what
//! prints it) ask that first. Taken from the variable into a place declared `T | undefined` (a
//! parameter, a field, a result), it is `undefined`.
//!
//! Only the cast's own value: a `null` in a field, an element or a parameter of the cast type
//! still stops with a `TypeError`, since a default there would take an `undefined` for a missing
//! value.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::body::{FnCx, Frame, LocalId, Want};
use crate::hir::{self, ExprKind as H, Nothing, StmtKind as S, TyId};

/// The name of the hidden variable next to `name` (no source name holds a `#` there).
fn flag_name(name: &str) -> String {
    format!("{name}#null")
}

/// How the hidden variable holding a cast's operand is named.
const HELD: &str = "#cast";

fn ident(name: String, span: Span) -> ast::Expr {
    synth(ast::ExprKind::Ident(ast::Ident { name, span }), span)
}

fn boolean(b: bool, span: Span) -> ast::Expr {
    synth(ast::ExprKind::Lit(ast::Lit::Bool(b)), span)
}

/// Is `l` a variable of an enclosing function that frame `f` captures?
fn captured(f: &Frame, l: LocalId) -> bool {
    f.captures.iter().any(|c| c.inner == l)
}

impl FnCx<'_, '_> {
    /// `e` as the cast of a dynamic value to a `T | undefined` that may take its `null`: the
    /// operand and the type as written.
    fn cast_to_undefined<'e>(
        &mut self,
        e: &'e ast::Expr,
    ) -> Option<(&'e ast::Expr, &'e ast::TypeExpr)> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(e).kind else {
            return None;
        };
        // One this module made (`split_cast`).
        if matches!(&expr.kind, ast::ExprKind::Ident(id) if id.name.starts_with(HELD)) {
            return None;
        }
        // Its errors are the cast's own check's to report.
        let diags = self.cx.diags.len();
        let target = self.resolve(ty);
        self.cx.diags.truncate(diags);
        (self.takes_null(target) && !self.strict_casts.contains(&strip_parens(e).span))
            .then_some(())?;
        let operand = self.remembered_type(expr)?;
        self.cx.dynamic(operand).is_some().then_some((expr, ty))
    }

    /// Is `t` a `T | undefined` whose `T` holds no `null` itself?
    fn takes_null(&self, t: TyId) -> bool {
        self.cx.ty.nothing_of(t) == Some(Nothing::Undefined)
            && (self.cx.ty.opt_payload(t)).is_some_and(|p| {
                self.cx.dynamic(p).is_none()
                    && !self.cx.has_type_params(p)
                    && !self.cx.ty.has_error(p)
            })
    }

    /// The hidden variable of the variable `e` names, when it has one: declared in the scope
    /// that declares the variable.
    fn null_flag(&self, e: &ast::Expr) -> Option<ast::Expr> {
        if !self.null_flags {
            return None;
        }
        let ast::ExprKind::Ident(id) = &strip_parens(e).kind else {
            return None;
        };
        let flag = flag_name(&id.name);
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            for s in f.scopes.iter().rev() {
                match s.names.get(&id.name) {
                    Some(&l) if captured(f, l) => {}
                    Some(_) => {
                        return s.names.contains_key(&flag).then(|| ident(flag, id.span));
                    }
                    None => {}
                }
            }
        }
        None
    }

    /// The statements that evaluate the operand of `e`, a cast that may take a `null`, into a
    /// hidden variable, with the test whether it is `null` and the value of the cast.
    fn split_cast(
        &mut self,
        (operand, ty): (&ast::Expr, &ast::TypeExpr),
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> (ast::Expr, ast::Expr) {
        let name = ast::Ident {
            name: format!("{HELD}{}", self.f.locals.len()),
            span: operand.span,
        };
        let held = self.expr(operand, None, Want::Move);
        self.hidden_local(name.clone(), held, false, out);
        let held = synth(ast::ExprKind::Ident(name), operand.span);
        let null = synth(ast::ExprKind::Lit(ast::Lit::Null), span);
        let test = synth(
            ast::ExprKind::Binary {
                op: ast::BinaryOp::StrictEq,
                lhs: Box::new(held.clone()),
                rhs: Box::new(null),
            },
            span,
        );
        let cast = ast::ExprKind::Cast {
            expr: Box::new(held),
            ty: ty.clone(),
        };
        (test, synth(cast, span))
    }

    /// `flag ? undefined : cast`.
    fn null_as_undefined(flag: ast::Expr, cast: ast::Expr, span: Span) -> ast::Expr {
        let kind = ast::ExprKind::Cond {
            cond: Box::new(flag),
            then: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Undefined), span)),
            els: Box::new(cast),
        };
        synth(kind, span)
    }

    /// The untyped `const name = held.parent as T | undefined` (`simple_decl`): declared here
    /// (`true`) when the cast may take a `null`.
    pub(crate) fn cast_null_let(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let (None, Some(e)) = (ann, &v.init) else {
            return false;
        };
        let Some(init) = self.cast_null_decl(name, e, out) else {
            return false;
        };
        let v = ast::VarDecl {
            init: Some(init),
            ..v.clone()
        };
        self.simple_decl(&v, name, ann, span, out);
        true
    }

    /// `const v = <cast that may take a null>`, or `const v = w` of a variable that has a hidden
    /// one: declares `v`'s and gives the initializer to check instead, when it is another.
    fn cast_null_decl(
        &mut self,
        name: &ast::Ident,
        e: &ast::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> Option<ast::Expr> {
        if name.name.starts_with('#') {
            return None;
        }
        let bool_ = self.cx.ty.bool_;
        let flag = ast::Ident {
            name: flag_name(&name.name),
            span: name.span,
        };
        if let Some(of) = self.null_flag(e) {
            let h = self.expr(&of, Some(bool_), Want::Move);
            self.hidden_local(flag, h, true, out);
            return None;
        }
        let cast = self.cast_to_undefined(e)?;
        let (test, cast) = self.split_cast(cast, e.span, out);
        let h = self.expr(&test, Some(bool_), Want::Move);
        self.hidden_local(flag.clone(), h, true, out);
        self.null_flags = true;
        let flag = synth(ast::ExprKind::Ident(flag), e.span);
        Some(Self::null_as_undefined(flag, cast, e.span))
    }

    /// `v = value` of a variable with a hidden one, which takes whether `value` is a cast's
    /// `null`. `None` for any other assignment.
    pub(super) fn cast_null_assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<(hir::Expr, bool)> {
        // `v ??= d` and `v ||= d` take `d` for a `null`, and `v &&= d` leaves it.
        let fills = matches!(op, Some(ast::BinaryOp::Nullish | ast::BinaryOp::Or));
        let ands = op == Some(ast::BinaryOp::And);
        if std::mem::take(&mut self.null_flag_written) || (op.is_some() && !fills && !ands) {
            return None;
        }
        let flag = self.null_flag(target)?;
        let ast::ExprKind::Ident(id) = &strip_parens(target).kind else {
            return None;
        };
        if ands {
            // `v && (v = d)`: a `null` stays.
            let set = ast::ExprKind::Assign {
                op: None,
                target: Box::new(target.clone()),
                value: Box::new(value.clone()),
            };
            let kind = ast::ExprKind::Binary {
                op: ast::BinaryOp::And,
                lhs: Box::new(target.clone()),
                rhs: Box::new(synth(set, span)),
            };
            return Some((self.expr(&synth(kind, span), None, Want::Move), true));
        }
        let mut lets = vec![];
        let (test, value) = if fills {
            (boolean(false, span), value.clone())
        } else if let Some(cast) = self.cast_to_undefined(value) {
            let (test, cast) = self.split_cast(cast, span, &mut lets);
            (test, Self::null_as_undefined(flag.clone(), cast, span))
        } else if let Some(of) = self.null_flag(value) {
            (of, value.clone())
        } else {
            // The value may read the variable as it was.
            let reads = self.arrow_scans.free_names(value);
            let value = match reads.binary_search(&id.name).is_ok() {
                true => {
                    let ty = self.narrowed_or_declared(target);
                    let h = self.expr_coerce(value, ty, Want::Move);
                    let name = ast::Ident {
                        name: format!("{HELD}{}", self.f.locals.len()),
                        span: value.span,
                    };
                    self.hidden_local(name.clone(), h, false, &mut lets);
                    synth(ast::ExprKind::Ident(name), value.span)
                }
                false => value.clone(),
            };
            (boolean(false, span), value)
        };
        let set = self.assign(None, &flag, &test, span);
        lets.push(hir::Stmt {
            kind: S::Expr(set),
            span,
        });
        self.null_flag_written = true;
        let (h, valued) = self.assign_as(op, target, &value, as_value, span);
        self.null_flag_written = false;
        Some((self.with_lets(lets, h), valued))
    }

    /// The type an assignment to variable `target` takes.
    fn narrowed_or_declared(&mut self, target: &ast::Expr) -> TyId {
        let ast::ExprKind::Ident(id) = &strip_parens(target).kind else {
            return self.cx.ty.error;
        };
        match self.lookup_local(&id.name, id.span) {
            Some(l) => self.f.locals[l.0 as usize].ty,
            None => self.cx.ty.error,
        }
    }

    /// `e`, a variable with a hidden one or a cast that may take a `null`, where the program can
    /// tell a `null` from `undefined`: `null_is` when it is one, else what `other` gives for the
    /// value. `None` for any other expression.
    pub(crate) fn or_cast_null(
        &mut self,
        e: &ast::Expr,
        null_is: impl FnOnce(&mut Self) -> hir::Expr,
        other: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> Option<hir::Expr> {
        if self.null_flag_read {
            return None;
        }
        let mut lets = vec![];
        let (test, value) = match self.null_flag(e) {
            Some(flag) => (flag, e.clone()),
            None => {
                let cast = self.cast_to_undefined(e)?;
                self.split_cast(cast, e.span, &mut lets)
            }
        };
        let bool_ = self.cx.ty.bool_;
        let cond = self.expr(&test, Some(bool_), Want::Move);
        let then = null_is(self);
        self.null_flag_read = true;
        let els = other(self, &value);
        self.null_flag_read = false;
        let (ty, span) = (els.ty, e.span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let h = self.mk(kind, ty, span);
        Some(self.with_lets(lets, h))
    }

    /// `other === null` or `other === undefined` (`word`, `null_compare`) where `other` may be the
    /// `null` of a cast.
    pub(super) fn cast_null_compare(
        &mut self,
        other: &ast::Expr,
        word: &str,
        strict: bool,
        is_eq: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        if !strict {
            return None;
        }
        if word == "undefined" {
            self.note_null_kept(other);
        }
        let holds = (word == "null") == is_eq;
        let null_is = |s: &mut Self| s.bool_lit(holds, span);
        let test = |s: &mut Self, e: &ast::Expr| s.null_compare(e, word, strict, is_eq, span);
        self.or_cast_null(other, null_is, test)
    }

    /// `e`, a variable with a hidden one or a cast that may take a `null`, as it is in Node:
    /// `null_is ? null : e`, a `T | null | undefined`. `None` for any other expression.
    fn as_in_node(&mut self, e: &ast::Expr, lets: &mut Vec<hir::Stmt>) -> Option<ast::Expr> {
        if self.null_flag_read {
            return None;
        }
        let (test, value) = match self.null_flag(e) {
            Some(flag) => (flag, e.clone()),
            None => {
                let cast = self.cast_to_undefined(e)?;
                self.split_cast(cast, e.span, lets)
            }
        };
        let kind = ast::ExprKind::Cond {
            cond: Box::new(test),
            then: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Null), e.span)),
            els: Box::new(value),
        };
        Some(synth(kind, e.span))
    }

    /// `f` of `e` where its value is used as it is (printed, a part of a string, `String(e)`),
    /// with the `null` of a cast in its place. `None` for any other expression.
    pub(crate) fn shown_cast_null(
        &mut self,
        e: &ast::Expr,
        f: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> Option<hir::Expr> {
        let mut lets = vec![];
        let e = self.as_in_node(e, &mut lets)?;
        let h = f(self, &e);
        Some(self.with_lets(lets, h))
    }

    /// `lhs === rhs` (`op`, without its strictness) where an operand may be the `null` of a cast, which is not
    /// an `undefined`. `None` when neither is.
    pub(super) fn cast_null_eq(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let literal = |e: &ast::Expr| matches!(strip_parens(e).kind, ast::ExprKind::Lit(_));
        if literal(lhs) || literal(rhs) {
            return None;
        }
        let mut lets = vec![];
        let l = self.as_in_node(lhs, &mut lets);
        // A cast on the right is evaluated after the left operand, in its place.
        let r = match strip_parens(rhs).kind {
            ast::ExprKind::Ident(_) => self.as_in_node(rhs, &mut lets),
            _ => None,
        };
        // The one that may be `null` first: its type is what the other is checked against.
        let (first, second) = match (l, r) {
            (Some(l), Some(r)) => (l, r),
            (Some(l), None) => (l, rhs.clone()),
            (None, Some(r)) => (r, lhs.clone()),
            (None, None) => return None,
        };
        let kind = ast::ExprKind::Binary {
            op: match op {
                ast::BinaryOp::Eq => ast::BinaryOp::StrictEq,
                _ => ast::BinaryOp::StrictNotEq,
            },
            lhs: Box::new(first),
            rhs: Box::new(second),
        };
        let h = self.expr(&synth(kind, span), None, Want::Borrow);
        Some(self.with_lets(lets, h))
    }

    /// The program told `e`, a variable with a hidden one, apart from `undefined`
    /// (`v !== undefined`, `typeof v`): its value may be `null` where that narrows it, so it is
    /// checked where it is used (`checked_copies`).
    pub(crate) fn note_null_kept(&mut self, e: &ast::Expr) {
        if self.null_flag(e).is_some() {
            if let Some(l) = self.named_local(strip_parens(e)) {
                self.f.checked_copies.insert(l);
            }
        }
    }

    /// Does the variable `name` have a hidden one?
    pub(crate) fn holds_cast_null(&self, name: &str, span: Span) -> bool {
        self.null_flag(&ident(name.to_string(), span)).is_some()
    }

    /// The arguments `args` of a call of `c`: a parameter with a default would take it for the
    /// `undefined` a cast's `null` becomes, where Node passes the `null`. There a cast stops with
    /// its `TypeError`, and a variable holding one stops too. `None` when there is none.
    pub(super) fn null_for_defaults(
        &mut self,
        c: &super::args::Callable,
        args: &[ast::Expr],
    ) -> Option<Vec<ast::Expr>> {
        let mut out: Option<Vec<ast::Expr>> = None;
        for (k, (a, p)) in args.iter().zip(&c.params).enumerate() {
            let takes_default = (p.default.as_ref()).is_some_and(|d| !self.is_undefined_lit(d));
            if !takes_default {
                continue;
            }
            if let ast::ExprKind::Cast { .. } = &strip_parens(a).kind {
                self.strict_casts.insert(strip_parens(a).span);
            } else if let Some(flag) = self.null_flag(a) {
                let msg =
                    "TypeError: `null` cast from an `any` passed for a parameter with a default";
                let msg = synth(ast::ExprKind::Lit(ast::Lit::Str(msg.into())), a.span);
                let stop = ast::ExprKind::Call {
                    callee: Box::new(ident("panic".into(), a.span)),
                    type_args: vec![],
                    args: vec![msg],
                    optional: false,
                };
                let kind = ast::ExprKind::Cond {
                    cond: Box::new(flag),
                    then: Box::new(synth(stop, a.span)),
                    els: Box::new(a.clone()),
                };
                out.get_or_insert_with(|| args.to_vec())[k] = synth(kind, a.span);
            }
        }
        out
    }

    /// `e` initializes a module variable without a written type, which has no hidden one: a cast
    /// that would take a `null` stops with its `TypeError`.
    pub(crate) fn module_cast(&mut self, e: &ast::Expr) {
        if let ast::ExprKind::Cast { .. } = &strip_parens(e).kind {
            self.strict_casts.insert(strip_parens(e).span);
        }
    }

    /// `expr as ty` that may take a `null`, where a `T | undefined` is wanted.
    pub(super) fn cast_null_value(&mut self, cast: &ast::Expr) -> Option<hir::Expr> {
        let parts = self.cast_to_undefined(cast)?;
        let mut lets = vec![];
        let (test, value) = self.split_cast(parts, cast.span, &mut lets);
        let e = Self::null_as_undefined(test, value, cast.span);
        let h = self.expr(&e, None, Want::Move);
        Some(self.with_lets(lets, h))
    }
}
