//! An array element whose reader only asks whether it is there: a condition, `!xs[i]`,
//! `xs[i] || d`, `typeof xs[i]`, `xs[i]?.f`, `xs[i] as T | undefined`. It is `undefined` past the
//! end, as in JavaScript, where any other read of one stops the program (`IndexReads::open`).
//!
//! The test is written out where the array is a path (`xs`, `this.rows`, `grid[r]`), so that the
//! index keeps its type and the element is read where it is:
//!
//! ```text
//! if (xs[i])      →  i >= 0 && i < xs.length && <xs[i] is truthy>
//! xs[i]?.f        →  i >= 0 && i < xs.length ? xs[i].f : undefined
//! ```
//!
//! Any other array (`line.split(" ")[2]`) is read by std's `[ARRAY_GET]` (`checked_array_read`).

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::object_builtins::strip_parens;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId};

/// What the test of an element (`element_test`) gives: the temporaries it needs and the test.
pub(super) struct Present {
    stmts: Vec<hir::Stmt>,
    cond: hir::Expr,
}

impl FnCx<'_, '_> {
    /// `e` is about to be checked where its value is only asked for being there (module docs).
    pub(in crate::body) fn asks_for_element(&mut self, e: &ast::Expr) {
        let e = strip_parens(e);
        let awaited = matches!(e.kind, E::Await(_));
        if awaited || super::optional_chain::in_optional_chain(e) {
            self.index_reads.link = Some(e.span);
        } else if matches!(e.kind, E::Index { .. }) {
            self.open_element(e.span);
        }
    }

    /// The element read at `span` is asked for being there.
    pub(super) fn open_element(&mut self, span: Span) {
        (self.index_reads.open, self.index_reads.asked) = (Some(span), true);
    }

    /// Is the element read at `span` asked for being there, so that its test may be written out?
    pub(super) fn element_asked(&self, span: Span) -> bool {
        self.index_reads.asked && self.index_reads.open == Some(span)
    }

    /// Does the optional chain (or `await` of one) at `span`, expected as `exp`, take the
    /// `undefined` of an element past the end: `takes_undefined`, the object of an outer link that
    /// does, or a value nothing takes?
    pub(super) fn takes_past_end(&self, exp: Option<TyId>, span: Span) -> bool {
        self.index_reads.link == Some(span)
            || exp == Some(self.cx.ty.unit)
            || self.takes_undefined(exp, span)
    }

    /// The type the element read at `span` of an `obj` is expected to have: `exp`, or with
    /// `undefined` where the read is asked for being there or ends an optional chain that may
    /// give it.
    pub(super) fn open_read_type(
        &mut self,
        obj: TyId,
        index: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> Option<TyId> {
        if self.index_reads.open != Some(span) {
            return exp;
        }
        self.index_reads.open = None;
        let elem = match self.array_rest_position(obj, index) {
            Some((at, _)) => at,
            None => match self.cx.ty.array_elem(obj) {
                Some(elem) => elem,
                None => return exp,
            },
        };
        match self.cx.ty.nothing_of(elem) {
            Some(Nothing::Undefined | Nothing::Both) => exp,
            _ => Some(self.cx.ty.option_of(elem, Nothing::Undefined)),
        }
    }

    /// The test that the element read `e` is there, and the read, when `e` is `<path>[i]` of an
    /// array whose elements are never `undefined` (module docs).
    pub(super) fn present_element(&mut self, e: &ast::Expr) -> Option<(Present, ast::Expr)> {
        let e = strip_parens(e);
        let E::Index {
            object,
            index,
            optional: false,
            more,
        } = &e.kind
        else {
            return None;
        };
        if !more.is_empty()
            || !is_array_path(object)
            || !is_plain_index(index)
            || self.cx.scopes[self.module].is_std
        {
            return None;
        }
        let of = self.peek_ty(object)?;
        let elem = self.cx.ty.array_elem(of)?;
        let undefined = self.cx.dynamic(elem).is_some()
            || (self.cx.ty.nothing_of(elem)).is_some_and(Nothing::has_undefined);
        if undefined || self.cx.ty.is_bottom(elem) || self.cx.ty.array_rest_of(of).is_some() {
            return None;
        }
        let (stmts, cond, read) = self.element_test(e)?;
        let cond = self.expr(&cond, Some(self.cx.ty.bool_), Want::Move);
        Some((Present { stmts, cond }, read))
    }

    /// The element read `e` tested for truthiness, as a `bool`: false past the end.
    pub(in crate::body) fn tested_element(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let (present, read) = self.present_element(e)?;
        let value = self.expr(&read, None, Want::Borrow);
        let truthy = self.truthy(value);
        let test = self.logic_op(true, present.cond, truthy, e.span);
        Some(self.with_temps_value(present.stmts, test))
    }

    /// The element read `object[index]`, asked for at `span` (`IndexReads::open`), as a
    /// `T | undefined`.
    pub(super) fn element_or_undefined(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        // The read itself is of an element that is there.
        self.index_reads.open = None;
        let kind = E::Index {
            object: Box::new(object.clone()),
            index: Box::new(index.clone()),
            optional: false,
            more: vec![],
        };
        let Some((present, read)) = self.present_element(&at(kind, span)) else {
            self.index_reads.open = Some(span);
            return None;
        };
        let value = self.expr(&read, None, Want::Move);
        Some(self.where_present(present, value, span))
    }

    /// `<value>[index]`, the end of an optional chain on the place `value`, as a
    /// `T | undefined`: `element_or_undefined` with a name for `value`.
    pub(super) fn chained_element(
        &mut self,
        value: hir::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !crate::body::places::is_place(&value) || self.cx.ty.array_elem(value.ty).is_none() {
            return Err(value);
        }
        let name = format!("<elements@{}>", span.lo);
        let (l, mode) = self.option_binding(&value, value.ty, &name, false);
        self.push_scope();
        if let Some(scope) = self.f.scopes.last_mut() {
            scope.names.insert(name.clone(), l);
        }
        let object = at(E::Ident(ast::Ident { name, span }), span);
        let element = self.element_or_undefined(&object, index, span);
        self.pop_scope();
        let Some(body) = element else {
            return Err(value);
        };
        let ty = body.ty;
        let arms = vec![hir::Arm {
            pat: self.pat(hir::PatKind::Binding(l, mode), value.ty, span),
            guard: None,
            body,
        }];
        let scrutinee = Box::new(value);
        Ok(self.mk(H::Match { scrutinee, arms }, ty, span))
    }

    /// `value` where the element it comes from is there, else `undefined`.
    pub(super) fn where_present(
        &mut self,
        present: Present,
        value: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        if self.cx.ty.is_bottom(value.ty) && value.ty != self.cx.ty.never {
            return value;
        }
        let (ty, then) = self.chain_value(value, span);
        let kind = H::If {
            cond: Box::new(present.cond),
            then: Box::new(then),
            els: Box::new(self.missing_value(ty, span)),
        };
        let e = self.mk(kind, ty, span);
        self.with_temps_value(present.stmts, e)
    }
}

fn at(kind: E, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// Is `e` read twice without running code twice, as written (a getter is found by
/// `element_test`, which then holds its value)?
fn is_array_path(e: &ast::Expr) -> bool {
    match &strip_parens(e).kind {
        E::Ident(_) | E::This => true,
        E::Member {
            object,
            optional: false,
            ..
        }
        | E::Index {
            object,
            optional: false,
            ..
        } => is_array_path(object),
        _ => false,
    }
}

/// Is the index `e` as written a whole number, as far as its code shows, with no call and no test
/// of its own? `[ARRAY_GET]` also gives `undefined` for a fraction (`xs[n / 2]`). `element_test`
/// checks an index twice, so one that held another element's test would double the work with each
/// level (`xs[xs[i] || 0] || 0`).
fn is_plain_index(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Lit(l) => matches!(l, ast::Lit::Int { .. }),
        E::Ident(_) | E::This => true,
        E::Paren(x) | E::Unary { expr: x, .. } | E::Update { target: x, .. } => is_plain_index(x),
        E::Member {
            object,
            optional: false,
            ..
        } => is_plain_index(object),
        E::Index {
            object,
            index,
            optional: false,
            more,
        } => more.is_empty() && is_plain_index(object) && is_plain_index(index),
        E::Binary { op, lhs, rhs } => {
            let whole = matches!(
                op,
                ast::BinaryOp::Add
                    | ast::BinaryOp::Sub
                    | ast::BinaryOp::Mul
                    | ast::BinaryOp::Rem
                    | ast::BinaryOp::BitAnd
                    | ast::BinaryOp::BitOr
                    | ast::BinaryOp::BitXor
                    | ast::BinaryOp::Shl
                    | ast::BinaryOp::Shr
            );
            whole && is_plain_index(lhs) && is_plain_index(rhs)
        }
        _ => false,
    }
}
