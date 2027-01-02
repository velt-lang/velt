//! Whether an argument of `new f(args)` of an `any` `f` (ctor_any.rs) fits the parameter it is
//! passed to, tested when the program runs, before the argument is converted (#4071).
//!
//! The conversion of an `any` to a typed parameter (`Intrinsic::AnyTo`) stops the program on a
//! value of another type. For a class constructed through `any`, a value that doesn't fit throws
//! the catchable `TypeError` of a class that can't be constructed with those arguments
//! (`anyNewClass`) instead. The test, for a parameter type:
//!
//! | type | test |
//! |---|---|
//! | `any`, `unknown`, a type parameter of the class | none |
//! | a primitive, a literal, a class, a promise | the test of a union member (`member_test_on`: `typeof`, `===`, `instanceof`) |
//! | `T \| null`, `T \| undefined` | the nothing the type allows (`null`, `undefined`, or both), or the test of `T` |
//! | a union | the test of one of its members |
//! | `T[]` | `Array.isArray`, and the test of `T` for each element |
//!
//! Any other type (a tuple, which an array held as `any` doesn't convert to, a record, an
//! interface, a function, a `Map`) has no test: the class is not constructed.

use velt_common::Span;

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, LocalId, Nothing, TyId, TyKind, UseMode};

/// How deep the test of nested types goes (`T[][]`, a union of tuples); deeper: no test.
const MAX_DEPTH: u32 = 6;

impl FnCx<'_, '_> {
    /// The test that the `any` in local `x` fits type `t` (module docs); `None` when `t` has no
    /// test.
    pub(super) fn any_fits(&mut self, x: LocalId, t: TyId, span: Span) -> Option<hir::Expr> {
        self.fit_at(x, t, 0, span)
    }

    fn fit_at(&mut self, x: LocalId, t: TyId, depth: u32, span: Span) -> Option<hir::Expr> {
        if depth > MAX_DEPTH {
            return None;
        }
        if self.cx.dynamic(t).is_some() || matches!(self.cx.ty.kind(t), TyKind::Param(_)) {
            return Some(self.fit_bool(true, span));
        }
        if self.cx.lit_value(t).is_none() {
            if let Some(members) = self.cx.union_members(t) {
                let mut tests = vec![];
                for m in members {
                    tests.push(self.fit_at(x, m, depth + 1, span)?);
                }
                return Some(self.fit_any(tests, span));
            }
        }
        match self.cx.ty.kind(t).clone() {
            TyKind::Option(inner, which) => {
                let nothing = self.fit_nothing(x, which, span);
                let some = self.fit_at(x, inner, depth + 1, span)?;
                Some(self.fit_any(vec![nothing, some], span))
            }
            TyKind::Array(e) => {
                let is_array = self.fit_is_array(x, span);
                // Elements of any value: no loop over them.
                if self.cx.dynamic(e).is_some() || matches!(self.cx.ty.kind(e), TyKind::Param(_)) {
                    return Some(is_array);
                }
                let elems = self.fit_elements(x, e, 0, depth, span)?;
                Some(self.fit_all(vec![is_array, elems], span))
            }
            // A tuple: an array held as `any` doesn't convert to one (its elements are `any`s).
            TyKind::Tuple(_) => None,
            TyKind::FnPtr { .. } => None,
            _ => {
                let read = self.mk(
                    H::Local(x, UseMode::Borrow),
                    self.f.locals[x.0 as usize].ty,
                    span,
                );
                self.member_test_on(read.clone(), read, t, span)
                    .map(|(test, _)| test)
            }
        }
    }

    /// `{ let e = v; <e fits t> }` (module docs).
    pub(super) fn fit_with(
        &mut self,
        e: LocalId,
        v: hir::Expr,
        t: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let test = self.any_fits(e, t, span)?;
        Some(self.fit_let(e, v, test, span))
    }

    /// `{ let l = v; value }`.
    pub(super) fn fit_let(
        &mut self,
        l: LocalId,
        v: hir::Expr,
        value: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        self.fit_block(vec![let_init(l, v, span)], value, span)
    }

    /// Every element of the array the `any` in `x` holds from index `from` on fits `t`
    /// (`Array.isArray` tested first).
    pub(super) fn fit_elements_from(
        &mut self,
        x: LocalId,
        t: TyId,
        from: usize,
        span: Span,
    ) -> Option<hir::Expr> {
        let elems = self.fit_elements(x, t, from, 0, span)?;
        let is_array = self.fit_is_array(x, span);
        Some(self.fit_all(vec![is_array, elems], span))
    }

    /// Every element of the array the `any` in `x` holds from index `from` on fits `t`: `ok`
    /// while `i < length`.
    fn fit_elements(
        &mut self,
        x: LocalId,
        t: TyId,
        from: usize,
        depth: u32,
        span: Span,
    ) -> Option<hir::Expr> {
        let (b, f64_) = (self.cx.ty.bool_, self.cx.ty.f64);
        let ok = self.new_local("<fits>", b, true, span, LocalKind::Temp);
        let i = self.new_local("<i>", f64_, true, span, LocalKind::Temp);
        let n = self.new_local("<n>", f64_, false, span, LocalKind::Temp);
        let local = |s: &mut Self, l: LocalId, t: TyId| s.mk(H::Local(l, UseMode::Borrow), t, span);
        let at = local(self, i, f64_);
        let (e, read) = self.fit_elem_temp(x, at, span);
        let test = self.fit_at(e, t, depth + 1, span)?;
        let test = self.fit_block(vec![read], test, span);
        let place = local(self, ok, b);
        let set_ok = self.fit_assign(place, test, span);
        let one = self.fit_num(1.0, span);
        let counter = local(self, i, f64_);
        let unit = self.cx.ty.unit;
        let step = self.mk(
            H::CompoundAssign {
                op: hir::BinOp::Add,
                place: Box::new(counter),
                value: Box::new(one),
            },
            unit,
            span,
        );
        let below = {
            let (l, r) = (local(self, i, f64_), local(self, n, f64_));
            self.fit_binary(hir::BinOp::Lt, l, r, span)
        };
        let still = local(self, ok, b);
        let cond = self.fit_all(vec![still, below], span);
        let yes = self.fit_bool(true, span);
        let zero = self.fit_num(from as f64, span);
        let len = self.fit_length(x, span);
        let stmts = vec![
            let_init(ok, yes, span),
            let_init(i, zero, span),
            let_init(n, len, span),
            hir::Stmt {
                kind: hir::StmtKind::While {
                    label: None,
                    cond: Box::new(cond),
                    body: Box::new(hir::Block {
                        stmts: vec![expr_stmt(set_ok, span)],
                        value: None,
                        span,
                    }),
                    step: Some(Box::new(step)),
                },
                span,
            },
        ];
        let value = local(self, ok, b);
        Some(self.fit_block(stmts, value, span))
    }

    /// A temporary holding `x[i]` (an `any`), and the statement that reads it.
    fn fit_elem_temp(&mut self, x: LocalId, i: hir::Expr, span: Span) -> (LocalId, hir::Stmt) {
        let any = self.f.locals[x.0 as usize].ty;
        let arr = self.mk(H::Local(x, UseMode::Borrow), any, span);
        let v = self.any_op(Intrinsic::AnyIndex, vec![arr, i], any, span);
        let e = self.new_local("<elem>", any, false, span, LocalKind::Temp);
        (e, let_init(e, v, span))
    }

    /// `x.length` of the `any` in `x`, as a number.
    fn fit_length(&mut self, x: LocalId, span: Span) -> hir::Expr {
        let any = self.f.locals[x.0 as usize].ty;
        let arr = self.mk(H::Local(x, UseMode::Borrow), any, span);
        let key = self.mk(
            H::Lit(hir::Lit::Str("length".into())),
            self.cx.ty.str_,
            span,
        );
        let v = self.any_op(Intrinsic::AnyGet, vec![arr, key], any, span);
        let t = self.new_local("<len>", any, false, span, LocalKind::Temp);
        let read = self.mk(H::Local(t, UseMode::Borrow), any, span);
        let f64_ = self.cx.ty.f64;
        let n = self.intrinsic(Intrinsic::AnyToNumber, vec![read], f64_, span);
        self.fit_block(vec![let_init(t, v, span)], n, span)
    }

    /// `Array.isArray` of the `any` in `x`.
    fn fit_is_array(&mut self, x: LocalId, span: Span) -> hir::Expr {
        let any = self.f.locals[x.0 as usize].ty;
        let read = self.mk(H::Local(x, UseMode::Borrow), any, span);
        let b = self.cx.ty.bool_;
        self.intrinsic(Intrinsic::AnyIsArray, vec![read], b, span)
    }

    /// The `any` in `x` holds `undefined` or `null` (`typeof` tags 0 and 1).
    /// The `any` in `x` holds a nothing the type allows (`which`): `typeof` tag 0 for
    /// `undefined`, 1 for `null`, either for both. The conversion takes only those.
    fn fit_nothing(&mut self, x: LocalId, which: Nothing, span: Span) -> hir::Expr {
        let any = self.f.locals[x.0 as usize].ty;
        let read = self.mk(H::Local(x, UseMode::Borrow), any, span);
        let i64_ = self.cx.ty.i64;
        let tag = self.intrinsic(Intrinsic::AnyTag, vec![read], i64_, span);
        let (op, n) = match which {
            Nothing::Undefined => (hir::BinOp::Eq, 0),
            Nothing::Null => (hir::BinOp::Eq, 1),
            Nothing::Both => (hir::BinOp::LtEq, 1),
        };
        let n = self.mk(H::Lit(hir::Lit::Int(velt_common::U128::new(n))), i64_, span);
        self.fit_binary(op, tag, n, span)
    }

    fn fit_any(&mut self, tests: Vec<hir::Expr>, span: Span) -> hir::Expr {
        self.fit_fold(hir::LogicOp::Or, tests, false, span)
    }

    pub(super) fn fit_all(&mut self, tests: Vec<hir::Expr>, span: Span) -> hir::Expr {
        self.fit_fold(hir::LogicOp::And, tests, true, span)
    }

    fn fit_fold(
        &mut self,
        op: hir::LogicOp,
        tests: Vec<hir::Expr>,
        empty: bool,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        let mut it = tests.into_iter();
        let Some(first) = it.next() else {
            return self.fit_bool(empty, span);
        };
        it.fold(first, |lhs, rhs| {
            self.mk(
                H::Logical {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                b,
                span,
            )
        })
    }

    fn fit_binary(
        &mut self,
        op: hir::BinOp,
        lhs: hir::Expr,
        rhs: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let b = self.cx.ty.bool_;
        self.mk(
            H::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            b,
            span,
        )
    }

    fn fit_assign(&mut self, place: hir::Expr, value: hir::Expr, span: Span) -> hir::Expr {
        let unit = self.cx.ty.unit;
        self.mk(
            H::Assign {
                place: Box::new(place),
                value: Box::new(value),
            },
            unit,
            span,
        )
    }

    fn fit_bool(&mut self, v: bool, span: Span) -> hir::Expr {
        let b = self.cx.ty.bool_;
        self.mk(H::Lit(hir::Lit::Bool(v)), b, span)
    }

    fn fit_num(&mut self, v: f64, span: Span) -> hir::Expr {
        let f64_ = self.cx.ty.f64;
        self.mk(H::Lit(hir::Lit::Float(v)), f64_, span)
    }

    /// `{ stmts; value }` as a value.
    fn fit_block(&mut self, stmts: Vec<hir::Stmt>, value: hir::Expr, span: Span) -> hir::Expr {
        let t = value.ty;
        self.mk(
            H::Block(hir::Block {
                stmts,
                value: Some(Box::new(value)),
                span,
            }),
            t,
            span,
        )
    }
}

fn let_init(local: LocalId, init: hir::Expr, span: Span) -> hir::Stmt {
    hir::Stmt {
        kind: hir::StmtKind::Let {
            local,
            init: Some(init),
        },
        span,
    }
}

fn expr_stmt(e: hir::Expr, span: Span) -> hir::Stmt {
    hir::Stmt {
        kind: hir::StmtKind::Expr(e),
        span,
    }
}
