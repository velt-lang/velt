//! What an index assignment used as a value (`(a[i] = v)`) has to hold while its index and value
//! run (#5488): JavaScript fixes the array first, so when either may put another one in the
//! variable's or field's place, the array is bound to a temporary before them.
//!
//! Whether something may is asked of the checked code, not of how it is written: `this.next` is a
//! field or a getter, and `x + 1` runs `x`'s `valueOf` where `x` is an `any`. Whatever isn't known
//! to run nothing of the program's counts as able to replace the array.

use velt_syntax::ast;
use velt_syntax::operators::SET_INDEX;

use super::assign_paths::{is_hoisted, is_plain_path, is_pure_place, is_pure_value, strip_parens};
use crate::body::{FnCx, Want};
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::visit_ref;

/// What a value is used for.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// Stored: converted when it is an `any` and the place is not.
    Stored { into_any: bool },
    /// An operand or an index: an object's `valueOf` or `toString` runs.
    Operand,
}

impl FnCx<'_, '_> {
    /// Element target `t` of an assignment used as a value, with its array, record or other
    /// object bound first when an index or `value` may put another one in its place
    /// (`(xs[0] = swap())`, `(xs[this.next] = 1)` with a getter `next`).
    pub(super) fn bind_replaceable(
        &mut self,
        t: ast::Expr,
        value: &ast::Expr,
        stmts: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        let ast::ExprKind::Index {
            object,
            index,
            more,
            optional,
        } = &t.kind
        else {
            return t;
        };
        if !is_plain_path(object) || is_hoisted(object) || self.never_replaced(object) {
            return t;
        }
        let Some(ty) = self.peek_ty(object) else {
            return t;
        };
        let element = match self.cx.ty.kind(ty) {
            TyKind::Array(e) => Some(*e),
            _ => None,
        };
        let into_any = element.is_some_and(|e| self.cx.dynamic(e).is_some());
        // The assignment itself holds an `any` or a typed array (an indexer class) while the
        // value runs, but not while an index does, which is bound here (#5503).
        let index_runs = self.runs_code(index, Use::Operand)
            || more.iter().any(|k| self.runs_code(k, Use::Operand));
        let holds = match element.is_some() || self.record_args(ty).is_some() {
            true => {
                index_runs
                    || self.runs_code(value, Use::Stored { into_any })
                    || !self.reads_only(object)
            }
            false => {
                index_runs && (self.cx.dynamic(ty).is_some() || self.has_instance_op(ty, SET_INDEX))
            }
        };
        if !holds {
            return t;
        }
        let kind = ast::ExprKind::Index {
            object: Box::new(self.bind_hoisted(object, stmts)),
            index: index.clone(),
            more: more.clone(),
            optional: *optional,
        };
        ast::Expr { kind, ..t }
    }

    /// May evaluating `e`, or using its value as `used`, run code of the program's?
    fn runs_code(&mut self, e: &ast::Expr, used: Use) -> bool {
        match &strip_parens(e).kind {
            ast::ExprKind::Unary { expr, .. } => self.runs_code(expr, Use::Operand),
            ast::ExprKind::Binary { op, lhs, rhs } => {
                let logical = matches!(
                    op,
                    ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish
                );
                let used = if logical { used } else { Use::Operand };
                self.runs_code(lhs, used) || self.runs_code(rhs, used)
            }
            ast::ExprKind::Cond { cond, then, els } => {
                [cond, then, els].iter().any(|e| self.runs_code(e, used))
            }
            // A conversion of an `any` reads its fields.
            ast::ExprKind::Cast { expr, .. } => match used {
                Use::Stored { .. } => self.runs_code(expr, Use::Stored { into_any: false }),
                Use::Operand => self.runs_code(expr, used),
            },
            ast::ExprKind::NonNull(expr) => self.runs_code(expr, used),
            ast::ExprKind::Call { callee, args, .. } => {
                !self.is_math_fn(callee) || args.iter().any(|a| self.runs_code(a, Use::Operand))
            }
            // Into an array's element (`a[0] = a[1] = 0`), which replaces no variable or field.
            ast::ExprKind::Assign { op, target, value } => {
                let target = strip_parens(target);
                let ast::ExprKind::Index { object, index, .. } = &target.kind else {
                    return true;
                };
                let array = is_pure_place(target)
                    && self
                        .peek_ty(object)
                        .is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::Array(_)));
                let used = match op {
                    Some(_) => Use::Operand,
                    None => Use::Stored { into_any: false },
                };
                !array
                    || !self.reads_only(object)
                    || self.runs_code(index, Use::Operand)
                    || self.runs_code(value, used)
            }
            _ if is_pure_value(e) => {
                let h = self.peeked(e);
                let quiet = match used {
                    Use::Stored { into_any } => into_any || self.cx.dynamic(h.ty).is_none(),
                    Use::Operand => self.is_primitive(h.ty),
                };
                !quiet || self.code_in(&h)
            }
            _ => true,
        }
    }

    /// Does reading `e` (a path) run nothing: variables and fields, no accessor?
    fn reads_only(&mut self, e: &ast::Expr) -> bool {
        let h = self.peeked(e);
        !self.code_in(&h)
    }

    /// `e`, a pure value, checked an extra time to look at.
    fn peeked(&mut self, e: &ast::Expr) -> hir::Expr {
        let mark = self.cx.diags.len();
        let h = self.expr(e, None, Want::Borrow);
        self.cx.diags.truncate(mark);
        h
    }

    /// May the checked `h` (a variable, member, element or literal, or an operator on such) run
    /// code of the program's? A call may, but one of std's or the compiler's on values that
    /// hold none (`xs.length`, an element of a typed array); and any read of an object where a
    /// proxy may be one.
    fn code_in(&mut self, h: &hir::Expr) -> bool {
        let proxies = self.program_makes_proxies();
        let (mut calls, mut runs): (Vec<Vec<TyId>>, bool) = (vec![], false);
        visit_ref::exprs_in(h, &mut |e| match &e.kind {
            H::Call { callee, args } => match callee {
                Callee::Intrinsic(Intrinsic::ArrayLen | Intrinsic::StrLen) => {}
                Callee::Intrinsic(_) => calls.push(args.iter().map(|a| a.ty).collect()),
                Callee::Def(d, _) if crate::any_iface_sites::std_def(self.cx, *d) => {
                    calls.push(args.iter().map(|a| a.ty).collect())
                }
                _ => runs = true,
            },
            H::Field { .. } | H::Index { .. } => runs |= proxies,
            H::Await(_) | H::New { .. } | H::Closure(_) | H::Throw(_) => runs = true,
            _ => {}
        });
        runs || calls.into_iter().flatten().any(|t| !self.holds_no_code(t))
    }

    /// Is a value of type `t` one std's code can use without running the program's: a primitive,
    /// or an object of a class of std's (a record may have accessors)?
    fn holds_no_code(&mut self, t: TyId) -> bool {
        if self.is_primitive(t) {
            return true;
        }
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, args) => {
                args.is_empty()
                    && self.cx.enum_info(*d).is_none()
                    && crate::any_iface_sites::std_def(self.cx, *d)
            }
            _ => false,
        }
    }

    /// Is every value of `t` a primitive of JavaScript's (or a nothing)?
    fn is_primitive(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Symbol
            | TyKind::Literal(_)
            | TyKind::Error => true,
            TyKind::Option(p, _) => self.is_primitive(*p),
            TyKind::Adt(d, _) => self.cx.enum_info(*d).is_some_and(|e| {
                (e.variants.iter()).all(|v| v.payload.iter().all(|&p| self.is_primitive(p)))
            }),
            _ => false,
        }
    }

    /// Is `callee` a function of JavaScript's `Math` (`Math.abs`), not of a name of the program's?
    fn is_math_fn(&mut self, callee: &ast::Expr) -> bool {
        let ast::ExprKind::Member { object, .. } = &strip_parens(callee).kind else {
            return false;
        };
        let ast::ExprKind::Ident(m) = &object.kind else {
            return false;
        };
        if crate::global_this::global_spelling(&m.name) != "Math" || self.is_local_name(&m.name) {
            return false;
        }
        let item = self.cx.lookup_item_at(self.module, "Math", m.span);
        let math = self.cx.prelude_adt("Math");
        math.is_some_and(|m| matches!(item, Some(crate::ctx::Item::Def(d)) if d == m))
    }

    /// Does path `e` name the same object whatever runs: `this`, or a `const`?
    fn never_replaced(&mut self, e: &ast::Expr) -> bool {
        let e = strip_parens(e);
        if !matches!(e.kind, ast::ExprKind::Ident(_)) {
            return matches!(e.kind, ast::ExprKind::This);
        }
        let h = self.peeked(e);
        match h.kind {
            H::Global(d) => self.cx.global(d).is_some_and(|g| !g.mutable),
            _ => self.const_local(&h),
        }
    }
}
