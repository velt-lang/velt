//! Compound assignment and `++`/`--` through operator methods (design operators.md, #2050).
//!
//! `a op= b` on a class, struct, vector or type parameter evaluates its target once and then:
//! - calls `a[Symbol.opAssign](b)` on the place, in place, when the type has that method (no
//!   new object per step: `acc += x` on a matrix); other references to the object see the
//!   change, as with Python's `+=` on a list;
//! - else assigns `a = a op b`, `op` resolved as for `a op b` (`operators.rs`).
//!
//! The target must be assignable either way, so whether a type defines `opAssign` never decides
//! whether code compiles. `++a` and a statement `a++` are `a += 1`; a postfix `a++` whose value
//! is used is `<old> = a; a = <old> + 1; <old>`, never in place: an in-place method would change
//! the object `<old>` names too.

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::{binary, block, stmt};
use super::setters::synth;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, LocalId, TyId, UseMode};
use velt_syntax::operators;

/// The temporary holding the target's value for `a = a op b`.
const OLD: &str = "<old>";
/// The temporary holding a value that names the target's variable (`v += v`).
const VALUE: &str = "<value>";

/// The variable `e` reads through (`this` for `this.a.b`), if it is a path.
fn root_name(e: &ast::Expr) -> Option<&str> {
    match &e.kind {
        ast::ExprKind::Ident(x) => Some(&x.name),
        ast::ExprKind::This => Some("this"),
        ast::ExprKind::Paren(inner) => root_name(inner),
        ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => {
            root_name(object)
        }
        _ => None,
    }
}

fn name_ref(name: &str, span: Span) -> ast::Expr {
    synth(
        ast::ExprKind::Ident(ast::Ident {
            name: name.into(),
            span,
        }),
        span,
    )
}

/// `new BigInt(1)`, by the class's qualified name (no source can write it; `Ctx::std_def`): what
/// `b++` adds to a bigint.
fn bigint_one(span: Span) -> ast::Expr {
    let name = ast::Ident {
        name: velt_common::std_item!(math_bigint, "BigInt").to_string(),
        span,
    };
    let class = ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![name],
            args: vec![],
        },
        span,
    };
    synth(
        ast::ExprKind::New {
            class: Box::new(class),
            args: vec![one(span)],
        },
        span,
    )
}

impl FnCx<'_, '_> {
    /// Does `e` run no code of the program's: a variable, a literal, or `new BigInt(k)` of
    /// literals, number variables and arithmetic on them (`bigint_compound`)? An operand of an
    /// operator inside must be a number: on a class, `a + b` and `-a` call its operator methods.
    fn runs_no_code(&mut self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Ident(_) | ast::ExprKind::Lit(_) => true,
            ast::ExprKind::Paren(x) => self.runs_no_code(x),
            ast::ExprKind::New { class, args } => {
                let named = matches!(&class.kind, ast::TypeExprKind::Named { path, args }
                    if args.is_empty() && path.len() == 1 && path[0].name == "BigInt");
                named && args.iter().all(|a| self.number_of_numbers(a))
            }
            _ => false,
        }
    }

    /// Is `e` a number literal, a variable of a number type, or operators on such operands
    /// only (which call no operator method)?
    fn number_of_numbers(&mut self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. }) => true,
            ast::ExprKind::Ident(_) => self.peek_ty(e).is_some_and(|t| self.is_number_ty(t)),
            ast::ExprKind::Paren(x) | ast::ExprKind::Unary { expr: x, .. } => {
                self.number_of_numbers(x)
            }
            ast::ExprKind::Binary { lhs, rhs, .. } => {
                self.number_of_numbers(lhs) && self.number_of_numbers(rhs)
            }
            _ => false,
        }
    }
}

/// `1`, what `++` adds.
fn one(span: Span) -> ast::Expr {
    synth(
        ast::ExprKind::Lit(ast::Lit::Int {
            value: velt_common::U128::new(1),
            suffix: None,
        }),
        span,
    )
}

impl FnCx<'_, '_> {
    /// `place op= value` on a type with operator methods; `Err` gives the place back for the
    /// built-in compound assignment.
    pub(super) fn place_compound_operator(
        &mut self,
        place: hir::Expr,
        op: ast::BinaryOp,
        (target, value): (&ast::Expr, &ast::Expr),
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.operator_type(place.ty) || operators::binary_method(op).is_none() {
            return Err(place);
        }
        // `b += 3` on a `BigInt` (`operator_bigint.rs`).
        let value_ty = match super::ops::untyped(value) {
            true => Some(self.cx.ty.f64),
            false => self.peek_ty(value),
        };
        if value_ty
            .is_some_and(|v| self.bigint_mixed(op, (place.ty, v), (target, value), true, span))
        {
            return Ok(self.error_expr(span));
        }
        // The place's indices are evaluated once, first (`arr[f(0)] += arr[f(1)]` calls `f(0)`
        // first).
        let mut place = place;
        let mut stmts = vec![];
        self.hoist_indices(&mut place, &mut stmts);
        // `v += v`, `m.a += m.a.b`: the value names the target's variable. It is passed as a
        // share of the same object (the method sees `other` change as it writes `this`), which
        // keeps the exclusive-access rule from refusing the call.
        if root_name(target).is_some() && root_name(target) == root_name(value) {
            self.push_scope();
            let v = self.expr(value, None, Want::Borrow);
            let v = self.share_if_place(v);
            self.bind_temp(VALUE, v, &mut stmts);
            let e = self.place_compound(place, op, &name_ref(VALUE, span), true, span);
            self.pop_scope();
            return Ok(self.with_temps_value(stmts, e));
        }
        let e = self.place_compound(place, op, value, true, span);
        Ok(self.with_temps(stmts, e))
    }

    /// `place op= value` with the place's indices already hoisted: in place when `in_place`
    /// allows it and the type has `[Symbol.opAssign]`, else `place = place op value`.
    fn place_compound(
        &mut self,
        place: hir::Expr,
        op: ast::BinaryOp,
        value: &ast::Expr,
        in_place: bool,
        span: Span,
    ) -> hir::Expr {
        let mut stmts = vec![];
        let assign = operators::assign_method(op).expect("ICE: a binary operator");
        if in_place && self.has_instance_op(place.ty, assign) && self.is_bigint(place.ty) {
            return self.bigint_compound(place, op, value, span);
        }
        if in_place && self.has_instance_op(place.ty, assign) {
            let prop = ast::Ident {
                name: assign.into(),
                span,
            };
            let call =
                self.method_call_on(place, &prop, &[], std::slice::from_ref(value), None, span);
            return self.with_temps(stmts, call);
        }
        let lty = place.ty;
        self.push_scope();
        let cur = self.place_read(&place, Want::Borrow);
        let cur = self.share_if_place(cur);
        self.bind_temp(OLD, cur, &mut stmts);
        let new = self.expr(
            &binary(op, name_ref(OLD, span), value.clone(), span),
            Some(lty),
            Want::Move,
        );
        self.pop_scope();
        let new = self.coerce(new, lty);
        let unit = self.cx.ty.unit;
        let kind = H::Assign {
            place: Box::new(place),
            value: Box::new(new),
        };
        let assign = self.mk(kind, unit, span);
        self.with_temps(stmts, assign)
    }

    /// `z op= v` on a `velt/math` `BigInt`, a value as in JavaScript (#3108): `z = z op v`, a new
    /// number, unless nothing can tell the difference: `z` a `let` variable of this function
    /// holding the number's only reference, then `z[Symbol.opAssign](v)` in place.
    /// `{ if (!isUnique(z)) z = z.clone(); z[opAssign](v) }`, one call of the method either way.
    /// Only for the arithmetic operators and a `v` that runs no code of the program's (a
    /// variable, a literal, `new BigInt(k)`), which so can neither assign `z` nor make another
    /// reference to it between the test and the write (`z += z` comes here as a temporary
    /// sharing `z`, `place_compound_operator`, so it is not unique). A parameter, a
    /// field, an element, or a binding of a pattern or a loop may lend a reference another holds
    /// (a borrow counts as the reference it borrows): always a new number there.
    fn bigint_compound(
        &mut self,
        place: hir::Expr,
        op: ast::BinaryOp,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        use ast::BinaryOp as B;
        let own_let = match place.kind {
            H::Local(l, _) => matches!(self.f.kinds[l.0 as usize], LocalKind::Let),
            _ => false,
        };
        let arithmetic = matches!(op, B::Add | B::Sub | B::Mul | B::Div | B::Rem);
        if !own_let || !arithmetic || !self.runs_no_code(value) {
            return self.place_compound(place, op, value, false, span);
        }
        let assign = operators::assign_method(op).expect("ICE: a binary operator");
        let (bool_ty, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
        let mut stmts = vec![];
        let target = self.place_read(&place, Want::Borrow);
        let callee = hir::Callee::Intrinsic(hir::Intrinsic::IsUnique);
        let cond = self.mk(
            H::Call {
                callee,
                args: vec![target],
            },
            bool_ty,
            span,
        );
        // Held elsewhere: `z` gets a copy of its own first, which the method then changes, so
        // `z` is a new number. One call of the method either way (inlined as the in-place
        // operator is without the test).
        let recv = self.place_read(&place, Want::Borrow);
        let ident = |name: &str| ast::Ident {
            name: name.into(),
            span,
        };
        let copy = self.method_call_on(recv, &ident("clone"), &[], &[], None, span);
        let fresh = self.mk(
            H::Assign {
                place: Box::new(place.clone()),
                value: Box::new(copy),
            },
            unit,
            span,
        );
        let kept = self.mk(H::Block(block(vec![], None, span)), unit, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(kept),
            els: Box::new(fresh),
        };
        let own = self.mk(kind, unit, span);
        stmts.push(stmt(hir::StmtKind::Expr(own), span));
        // `v` runs no code, so it is read after the test: no temporary (a share) of it.
        let call = self.method_call_on(
            place,
            &ident(assign),
            &[],
            std::slice::from_ref(value),
            None,
            span,
        );
        self.with_temps(stmts, call)
    }

    /// `++place` / `place--` on a type with operator methods (`as_value`: its value is used);
    /// `Err` gives the place back for the built-in update.
    pub(super) fn place_update_operator(
        &mut self,
        mut place: hir::Expr,
        op: ast::UpdateOp,
        prefix: bool,
        as_value: bool,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        if !self.operator_type(place.ty) {
            return Err(place);
        }
        let bop = match op {
            ast::UpdateOp::Inc => ast::BinaryOp::Add,
            ast::UpdateOp::Dec => ast::BinaryOp::Sub,
        };
        let lty = place.ty;
        // `b++` on a bigint adds `1n`, as JavaScript does.
        let wide = self.cx.widened(lty);
        let unit = match self.is_bigint(wide) {
            true => bigint_one(span),
            false => one(span),
        };
        let mut stmts = vec![];
        self.hoist_indices(&mut place, &mut stmts);
        if !as_value {
            let e = self.place_compound(place, bop, &unit, true, span);
            return Ok(self.with_temps(stmts, e));
        }
        if prefix {
            // `{ place += 1; place }`: the value read after the update (a new object when the
            // type has no `[Symbol.addAssign]`).
            let after = place.clone();
            let e = self.place_compound(place, bop, &unit, true, span);
            stmts.push(stmt(hir::StmtKind::Expr(e), span));
            let read = self.place_read(&after, Want::Borrow);
            let read = self.share_if_place(read);
            let b = block(stmts, Some(read), span);
            return Ok(self.mk(H::Block(b), lty, span));
        }
        // `{ const <postfix> = place; place = <postfix> + 1; <postfix> }`.
        let cur = self.place_read(&place, Want::Borrow);
        let cur = self.share_if_place(cur);
        let old = self.new_local("<postfix>", lty, false, span, LocalKind::Temp);
        stmts.push(stmt(
            hir::StmtKind::Let {
                local: old,
                init: Some(cur),
            },
            span,
        ));
        let e = self.place_compound(place, bop, &unit, false, span);
        stmts.push(stmt(hir::StmtKind::Expr(e), span));
        let value = self.read_temp(old, lty, span);
        let b = block(stmts, Some(value), span);
        Ok(self.mk(H::Block(b), lty, span))
    }

    /// The new value of `<old> op= v` in a read-then-write (an accessor's or an indexer's,
    /// `old` the temporary holding the value read): `{ <old>[Symbol.opAssign](v); <old> }` when
    /// its type has that method, else `<old> op v` (always for a `BigInt`, a value: the value
    /// read may be held elsewhere too).
    pub(super) fn rmw_compound_value(
        &mut self,
        op: ast::BinaryOp,
        (old, old_name): (LocalId, &str),
        old_ty: TyId,
        v: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let assign = operators::assign_method(op).filter(|_| !self.is_bigint(old_ty));
        if let Some(assign) = assign.filter(|a| self.has_instance_op(old_ty, a)) {
            let prop = ast::Ident {
                name: assign.into(),
                span,
            };
            let recv = self.mk(H::Local(old, UseMode::Borrow), old_ty, span);
            let call = self.method_call_on(recv, &prop, &[], std::slice::from_ref(v), None, span);
            let value = self.read_temp(old, old_ty, span);
            let b = block(
                vec![stmt(hir::StmtKind::Expr(call), span)],
                Some(value),
                span,
            );
            return self.mk(H::Block(b), old_ty, span);
        }
        let e = binary(op, name_ref(old_name, span), v.clone(), span);
        self.expr(&e, Some(old_ty), Want::Move)
    }
}
