//! A call of a built-in method through `any` (`v.toFixed(n)`, `v.toISOString()`, `v.reduce(f)`)
//! or a write of `v.length`, in a `try` with a `catch` of the same function, with an argument the
//! method may not take (#4186). The method runs in the slot of the value's type, which stops the
//! program with Node's error; so a check goes before it, a runtime fault as a typed call of such a
//! method is (range_faults.rs): it finds nothing where the `catch` takes no such error, and its
//! variant throws it where the `catch` does (std/lang/hooks/any_range.velt). The value and the
//! arguments are evaluated once, in their order, before the check. Only the names below, and no
//! literal the method takes, get one: any other call is the code it was.

use velt_common::Span;
use velt_syntax::ast;

use super::assign_paths::is_pure_value;
use super::range_faults::literal;
use crate::body::places::{is_place, set_place_mode};
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, IntTy, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The number of method `name` in std/lang/hooks/any_range.velt, and the arguments it takes of a
/// string or a number; for `length`, what an array's may be set to.
fn takes(name: &str) -> Option<(i32, std::ops::RangeInclusive<u128>)> {
    Some(match name {
        "repeat" => (0, 0..=1000),
        "padStart" | "padEnd" => (1, 0..=1_000_000),
        "toFixed" => (2, 0..=100),
        "toPrecision" => (3, 1..=100),
        "toString" => (4, 2..=36),
        "length" => (5, 0..=u32::MAX as u128),
        _ => return None,
    })
}

impl FnCx<'_, '_> {
    /// The receiver and the arguments of `recv.name(boxed)` (`args` as written), or of
    /// `recv.length = boxed`, and what goes before the call: the check of its argument, with what
    /// it reads bound (module docs).
    pub(super) fn range_checked(
        &mut self,
        recv: hir::Expr,
        (name, args): (&str, &[ast::Expr]),
        boxed: Vec<hir::Expr>,
        span: Span,
    ) -> (hir::Expr, Vec<hir::Expr>, Vec<hir::Stmt>) {
        let spread = |a: &ast::Expr| matches!(a.kind, ast::ExprKind::Spread(_));
        if self.f.catch_depth == 0
            || self.cx.scopes[self.module].is_std
            || args.iter().any(spread)
            || !may_fault(name, &boxed)
        {
            return (recv, boxed, vec![]);
        }
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_any_range));
        let mut stmts = vec![];
        let unit = self.cx.ty.unit;
        let plain = args.iter().all(is_pure_value);
        // Nothing runs between the check and the call that could change a place then.
        let recv = match plain && name != "length" && is_place(&recv) {
            true => recv,
            false => self.hoist_dynamic(recv, &mut stmts),
        };
        // `null.toFixed(f())` doesn't call `f`.
        if !plain {
            let key = ty::Str::of(self.key_lit(name, span));
            let check = hooks::any_member_pass(ty::Any::of(recv.clone()), key);
            let check = check.emit(self, unit, span);
            self.checked_first(check, &mut stmts);
        }
        let mut boxed: Vec<hir::Expr> = (boxed.into_iter())
            .map(|a| self.hoist_dynamic(a, &mut stmts))
            .collect();
        let v = ty::Any::of(recv.clone());
        let check = match name {
            "toISOString" => hooks::any_time_pass(v).emit(self, unit, span),
            "reduce" | "reduceRight" => hooks::any_empty_pass(v).emit(self, unit, span),
            "length" => {
                hooks::any_length_pass(v, ty::Any::of(boxed[0].clone())).emit(self, unit, span)
            }
            _ => {
                let method = takes(name).map_or(0, |(n, _)| n);
                let i32_ = self.cx.ty.intern(TyKind::Int(IntTy::I32));
                let method = self.mk(H::Lit(hir::Lit::Int(method as u128)), i32_, span);
                hooks::any_range_pass(v, ty::I32::of(method), ty::Any::of(boxed[0].clone()))
                    .emit(self, unit, span)
            }
        };
        self.checked_first(check, &mut stmts);
        // The call owns its arguments.
        for a in &mut boxed {
            set_place_mode(a, UseMode::Move);
        }
        (recv, boxed, stmts)
    }

    fn checked_first(&mut self, check: hir::Expr, stmts: &mut Vec<hir::Stmt>) {
        self.note_range_fault(&check);
        let span = check.span;
        let kind = hir::StmtKind::Expr(check);
        stmts.push(hir::Stmt { kind, span });
    }
}

/// May a call of method `name` with `args` raise an error the check finds?
fn may_fault(name: &str, args: &[hir::Expr]) -> bool {
    match name {
        "toISOString" => true,
        "reduce" | "reduceRight" => args.len() == 1,
        _ => match (takes(name), args.first()) {
            (Some((_, takes)), Some(a)) => !literal(unboxed(a)).is_some_and(|n| takes.contains(&n)),
            _ => false,
        },
    }
}

/// The value `h` boxes as an `any`.
fn unboxed(h: &hir::Expr) -> &hir::Expr {
    match &h.kind {
        H::ToDyn { expr, .. } => expr,
        _ => h,
    }
}
