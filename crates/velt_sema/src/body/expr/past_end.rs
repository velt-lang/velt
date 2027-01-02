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
//! An operand that is the value of such an expression is asked for too: the `xs[i]` of
//! `(ws[0] || xs[i]) || d` and of `(c ? xs[i] : d) || e`.
//!
//! So is a copy of a tested place that may have been cleared since (`(s?.next ?? s)?.tags`).
//!
//! Any other array (`line.split(" ")[2]`) is read by std's `[ARRAY_GET]` (`checked_array_read`), any
//! other typed array from a temporary (`typed_array_read`).

mod other_default;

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
        } else {
            self.ask_values(e);
        }
    }

    /// `await e` at `span`, expected as `exp`, asks for the element that `e` starts from where the
    /// `undefined` past the end may be its value.
    pub(super) fn await_asks(&mut self, e: &ast::Expr, exp: Option<TyId>, span: Span) {
        if self.takes_past_end(exp, span) {
            self.asks_for_element(e);
        }
    }

    /// `lhs || y` asks for `lhs`; `xs[i] && y` is the `undefined` past the end, where the type has
    /// room for it.
    pub(super) fn left_asks(
        &mut self,
        is_and: bool,
        lhs: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) {
        if !is_and || self.takes_undefined(exp, span) {
            self.asks_for_element(lhs);
        }
    }

    /// The type to test `lhs` as in `bools[i] || b`, a `bool`: it is `b` where there is no element,
    /// as where that is `false`.
    pub(super) fn bool_element(
        &mut self,
        is_and: bool,
        lhs: &ast::Expr,
        exp: Option<TyId>,
    ) -> Option<TyId> {
        let b = self.cx.ty.bool_;
        (!is_and && exp.is_none() && self.element_type(lhs) == Some(b)).then_some(b)
    }

    /// `xs[i] as T | undefined` says that the element may be missing.
    pub(super) fn cast_asks(&mut self, e: &ast::Expr, ty: &ast::TypeExpr) {
        use ast::TypeExprKind as T;
        let undefined = |t: &ast::TypeExpr| matches!(t.kind, T::Undefined);
        if matches!(&ty.kind, T::Union(ts) if ts.iter().any(undefined)) {
            self.asks_for_element(e);
        }
    }

    /// Notes the reads whose value may be that of `e`, whose left operands ask on their own.
    fn ask_values(&mut self, e: &ast::Expr) {
        let e = strip_parens(e);
        match &e.kind {
            E::Binary { op, lhs, rhs } => match op {
                ast::BinaryOp::Or | ast::BinaryOp::Nullish => self.ask_values(rhs),
                ast::BinaryOp::And => {
                    self.ask_values(lhs);
                    self.ask_values(rhs);
                }
                _ => {}
            },
            E::Cond { then, els, .. } => {
                self.ask_values(then);
                self.ask_values(els);
            }
            E::Index { .. } | E::Await(_) => {
                self.index_reads.values.insert(e.span);
            }
            _ if super::optional_chain::in_optional_chain(e) => {
                self.index_reads.values.insert(e.span);
            }
            // A copy of a tested place that may have been cleared since.
            E::Ident(_) if self.narrowed_copy(e) => {
                self.index_reads.values.insert(e.span);
            }
            _ => {}
        }
    }

    /// The nothing that the read noted as the value of `e` may be: that of the variable, for a copy
    /// of a tested place, or the `undefined` past the end.
    pub(super) fn asked_nothing(&mut self, e: &ast::Expr) -> Nothing {
        let l = match strip_parens(e).kind {
            E::Ident(_) => self.named_local(strip_parens(e)),
            _ => None,
        };
        l.and_then(|l| self.cx.ty.nothing_of(self.local_ty(l)))
            .unwrap_or(Nothing::Undefined)
    }

    /// May the value of `e` be a read that `ask_values` noted?
    pub(super) fn value_asked(&self, e: &ast::Expr) -> bool {
        if self.index_reads.values.is_empty() {
            return false;
        }
        let e = strip_parens(e);
        match &e.kind {
            E::Binary { op, lhs, rhs } => match op {
                ast::BinaryOp::Or | ast::BinaryOp::Nullish => self.value_asked(rhs),
                ast::BinaryOp::And => self.value_asked(lhs) || self.value_asked(rhs),
                _ => false,
            },
            E::Cond { then, els, .. } => self.value_asked(then) || self.value_asked(els),
            _ => self.index_reads.values.contains(&e.span),
        }
    }

    /// The read `read` of an element that is there (`present_element`), checked.
    fn read_present(&mut self, read: &ast::Expr, want: Want) -> hir::Expr {
        self.reading(read.span, |s| s.expr(read, None, want))
    }

    /// `f`, in which the element read at `span` is of one that is there.
    pub(super) fn reading<R>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> R) -> R {
        let asked = self.index_reads.values.remove(&span);
        // Asked for by the `||` it is the left side of, too (`left_asks`).
        if self.index_reads.open == Some(span) {
            self.index_reads.open = None;
        }
        let r = f(self);
        if asked {
            self.index_reads.values.insert(span);
        }
        r
    }

    /// The element type of the array that `e` reads an element of.
    fn element_type(&mut self, e: &ast::Expr) -> Option<TyId> {
        let E::Index { object, .. } = &strip_parens(e).kind else {
            return None;
        };
        let of = self.peek_ty(object)?;
        self.element_of(of)
    }

    /// What the elements of a value of type `t` are, for an array and a typed array.
    fn element_of(&self, t: TyId) -> Option<TyId> {
        let elem = self.cx.ty.array_elem(t);
        elem.or_else(|| self.typed_array_receiver(t).then_some(self.cx.ty.f64))
    }

    /// `obj[index]` of a typed array where the read is expected to be `T | undefined`, which
    /// `checked_array_read` gives an array's. `Err` gives the object back for any other.
    pub(super) fn typed_array_read(
        &mut self,
        obj: hir::Expr,
        index: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let undefined =
            (exp.and_then(|t| self.cx.ty.nothing_of(t))).is_some_and(Nothing::has_undefined);
        if !undefined
            || want == Want::BorrowMut
            || self.cx.scopes[self.module].is_std
            || !self.typed_array_receiver(obj.ty)
            || matches!(&strip_parens(index).kind,
                E::Lit(l) if !matches!(l, ast::Lit::Int { .. } | ast::Lit::Float { .. }))
            || (self.peek_ty(index)).is_some_and(|t| !self.cx.ty.is_numeric(t))
        {
            return Err(obj);
        }
        let mut stmts = vec![];
        let object = self.temp_ident("#elems", obj, &mut stmts);
        let at_index = match &index.kind {
            E::Lit(_) => index.clone(),
            _ => {
                let h = self.expr(index, None, Want::Move);
                self.temp_ident("#index", h, &mut stmts)
            }
        };
        let read = mk_index(&object, &at_index, span);
        let Some((more, cond, read)) = self.element_test(&read) else {
            return Ok(self.error_expr(span));
        };
        stmts.extend(more);
        let cond = self.expr(&cond, Some(self.cx.ty.bool_), Want::Move);
        let value = self.read_present(&read, Want::Move);
        let present = Present { stmts, cond };
        Ok(self.where_present(present, value, span))
    }

    /// `a ?? xs[i] ?? d` (`lhs` is `a ?? xs[i]`) as `a` and `xs[i] ?? d`, the same value, whose
    /// element is tested where it is read. Only for a `d` of the element's type, which `xs[i] ?? d`
    /// alone takes: another one (`?? o.alt`, `?? null`) joins its type to the whole's.
    pub(super) fn regrouped<'a>(
        &mut self,
        lhs: &'a ast::Expr,
        rhs: &ast::Expr,
    ) -> Option<(&'a ast::Expr, ast::Expr)> {
        let op = ast::BinaryOp::Nullish;
        let E::Binary {
            op: inner,
            lhs: a,
            rhs: m,
        } = &strip_parens(lhs).kind
        else {
            return None;
        };
        if *inner != op || !is_element(m) {
            return None;
        }
        let elem = self.element_type(m)?;
        let number = super::ops::untyped(rhs) && self.cx.ty.is_numeric(elem);
        if !number {
            let d = self.peek_ty(rhs)?;
            if self.cx.widened(d) != elem {
                return None;
            }
        }
        let kind = E::Binary {
            op,
            lhs: m.clone(),
            rhs: Box::new(rhs.clone()),
        };
        Some((a, at(kind, m.span.to(rhs.span))))
    }

    /// Is `e` an element read of an array, which gives `undefined` past the end when asked for?
    pub(super) fn may_be_past_end(&mut self, e: &ast::Expr) -> bool {
        self.element_type(e).is_some()
    }

    /// The element read at `span` is asked for being there.
    pub(super) fn open_element(&mut self, span: Span) {
        (self.index_reads.open, self.index_reads.asked) = (Some(span), true);
    }

    /// Is the element read at `span` asked for being there, so that its test may be written out?
    pub(super) fn element_asked(&self, span: Span) -> bool {
        self.index_reads.asked && self.index_reads.open == Some(span)
            || self.index_reads.values.contains(&span)
    }

    /// Does the optional chain (or `await` of one) at `span`, expected as `exp`, take the
    /// `undefined` of an element past the end: `takes_undefined`, the object of an outer link that
    /// does, or a value nothing takes?
    pub(super) fn takes_past_end(&self, exp: Option<TyId>, span: Span) -> bool {
        self.index_reads.link == Some(span)
            || self.index_reads.values.contains(&span)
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
        if self.index_reads.open != Some(span) && !self.index_reads.values.contains(&span) {
            return exp;
        }
        self.index_reads.open = None;
        let elem = match self.array_rest_position(obj, index) {
            Some((at, _)) => at,
            None => match self.element_of(obj) {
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
        let elem = self.element_of(of)?;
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
        let value = self.read_present(&read, Want::Borrow);
        let truthy = self.truthy(value);
        let test = self.logic_op(true, present.cond, truthy, e.span);
        Some(self.with_temps_value(present.stmts, test))
    }

    /// `typeof e === tag` (`negate`: `!==`) of an element read: the bounds decide past the end,
    /// the element's own `typeof` where it is there.
    pub(super) fn typeof_element(
        &mut self,
        e: &ast::Expr,
        tag: &str,
        negate: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        let elem = self.element_type(e)?;
        let null = self.cx.ty.nothing_of(elem).is_some();
        let (present, read) = self.present_element(e)?;
        let undefined = tag == "undefined";
        // The `null` of a `T | null` is no `undefined`, which its test would ask for (#930).
        let there = match undefined && null {
            true => self.bool_lit(false, span),
            false => self.reading(read.span, |s| s.typeof_present(&read, tag, false, span)),
        };
        let test = match undefined {
            true => {
                let missing = self.negated(present.cond, true, span);
                self.logic_op(false, missing, there, span)
            }
            false => self.logic_op(true, present.cond, there, span),
        };
        let test = self.negated(test, negate, span);
        Some(self.with_temps_value(present.stmts, test))
    }

    /// What `switch (typeof e)` matches for an element read `e` whose type fixes its `typeof`, and
    /// that type: `true` where the element is there, which is all the `switch` asks.
    pub(in crate::body) fn switched_element(&mut self, e: &ast::Expr) -> Option<(hir::Expr, TyId)> {
        let ty = self.element_type(e)?;
        let union = self.cx.union_def(ty).is_some() || self.cx.ty.nothing_of(ty).is_some();
        if union || self.open_member(ty) {
            return None;
        }
        let (present, _) = self.present_element(e)?;
        let there = self.bool_lit(true, e.span);
        Some((self.where_present(present, there, e.span), ty))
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
        let element = mk_index(object, index, span);
        let Some((present, read)) = self.present_element(&element) else {
            self.index_reads.open = Some(span);
            return None;
        };
        let value = self.read_present(&read, Want::Move);
        Some(self.where_present(present, value, span))
    }

    /// `element_or_undefined` of a read at `span` that is asked for being there and changes nothing.
    pub(super) fn asked_element(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut || !self.element_asked(span) {
            return None;
        }
        self.element_or_undefined(object, index, span)
    }

    /// `<value>[index]`, the end of an optional chain on the place `value`, as a
    /// `T | undefined`: `element_or_undefined` with a name for `value`.
    pub(super) fn chained_element(
        &mut self,
        value: hir::Expr,
        index: &ast::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !crate::body::places::is_place(&value) || self.element_of(value.ty).is_none() {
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

/// Is `e` an `xs[i]`?
pub(super) fn is_element(e: &ast::Expr) -> bool {
    matches!(strip_parens(e).kind, E::Index { .. })
}

fn at(kind: E, span: Span) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span,
    }
}

/// `object[index]`.
fn mk_index(object: &ast::Expr, index: &ast::Expr, span: Span) -> ast::Expr {
    let kind = E::Index {
        object: Box::new(object.clone()),
        index: Box::new(index.clone()),
        optional: false,
        more: vec![],
    };
    at(kind, span)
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
