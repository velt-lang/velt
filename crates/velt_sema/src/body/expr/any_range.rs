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
use crate::body::places::{is_place, set_place_mode};
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, IntTy, Intrinsic, TyKind, UseMode};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::range_literals::literal;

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

/// The methods of arrays, maps and sets whose first argument they call, and those of strings that
/// refuse a regular expression as it (`anyArgOrThrow`).
const CALLING: &[&str] = &[
    "every",
    "filter",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
    "forEach",
    "map",
    "reduce",
    "reduceRight",
    "some",
    "sort",
];
const SEARCHING: &[&str] = &[
    "endsWith",
    "includes",
    "matchAll",
    "replaceAll",
    "startsWith",
];

/// What `Intrinsic::AnyTag` gives for a function and for an object (velt_vir any.rs).
const TAG_FUNCTION: u128 = 6;
const TAG_OBJECT: u128 = 7;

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
        // Asked before they are bound: a bound function is an `any`.
        let refuses = self.refuses(name, &boxed);
        // (What the method itself throws leaves the slot. `length`, a date's text and that of a bigint,
        // which `String(b)` calls too, have no such method.)
        let here = self.f.catch_depth > 0 || matches!(name, "length" | "toISOString" | "toString");
        if !here
            || self.cx.scopes[self.module].is_std
            || args.iter().any(spread)
            || !(may_fault(name, &boxed) || refuses)
        {
            return (recv, boxed, vec![]);
        }
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_any_range));
        if refuses {
            self.cx
                .demand_std(velt_common::std_module!(lang_hooks_any_args));
        }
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
        // A check of what an argument is reads a variable where it is: the call takes it as written.
        if refuses && plain && boxed.iter().all(is_place) && !may_fault(name, &boxed) {
            self.argument_checked((&recv, name, boxed.first()), &mut stmts, span);
            return (recv, boxed, stmts);
        }
        let boxed: Vec<hir::Expr> = (boxed.into_iter())
            .map(|a| self.hoist_dynamic(a, &mut stmts))
            .collect();
        // Before `reduce` looks whether there is anything to call it with.
        if refuses {
            self.argument_checked((&recv, name, boxed.first()), &mut stmts, span);
        }
        if !may_fault(name, &boxed) {
            return (recv, moved(boxed), stmts);
        }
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
                let method = self.mk(
                    H::Lit(hir::Lit::Int(velt_common::U128::new(method as u128))),
                    i32_,
                    span,
                );
                hooks::any_range_pass(v, ty::I32::of(method), ty::Any::of(boxed[0].clone()))
                    .emit(self, unit, span)
            }
        };
        self.checked_first(check, &mut stmts);
        (recv, moved(boxed), stmts)
    }

    /// The check of `arg`, the first argument of `recv.name(…)`, made only where it holds what the
    /// method may refuse: anything but a function, or an object for one that searches a string.
    fn argument_checked(
        &mut self,
        (recv, name, arg): (&hir::Expr, &str, Option<&hir::Expr>),
        stmts: &mut Vec<hir::Stmt>,
        span: Span,
    ) {
        let (bool_, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
        let read = |e: &hir::Expr| {
            let mut e = e.clone();
            set_place_mode(&mut e, UseMode::Borrow);
            e
        };
        let key = ty::Str::of(self.key_lit(name, span));
        let given = self.mk(H::Lit(hir::Lit::Bool(arg.is_some())), bool_, span);
        // The check has shares of its own, made only where it runs: given the variables themselves,
        // a function whose parameters they are would keep them in memory for every call.
        let mut inner = vec![];
        let v = self.hoist_dynamic(recv.clone(), &mut inner);
        let a = self.hoist_dynamic(arg.unwrap_or(recv).clone(), &mut inner);
        let check = hooks::any_arg_pass(ty::Any::of(v), key, ty::Bool::of(given), ty::Any::of(a));
        let check = check.emit(self, unit, span);
        self.checked_first(check, &mut inner);
        let Some(arg) = arg else {
            return stmts.extend(inner);
        };
        let check = self.mk(
            H::Block(hir::Block {
                stmts: inner,
                value: None,
                span,
            }),
            unit,
            span,
        );
        let i64_ = self.cx.ty.intern(TyKind::Int(IntTy::I64));
        let (tag, holds) = match CALLING.contains(&name) {
            true => (TAG_FUNCTION, false),
            false => (TAG_OBJECT, true),
        };
        let kind = H::Binary {
            op: hir::BinOp::Eq,
            lhs: Box::new(self.intrinsic(Intrinsic::AnyTag, vec![read(arg)], i64_, span)),
            rhs: Box::new(self.mk(
                H::Lit(hir::Lit::Int(velt_common::U128::new(tag))),
                i64_,
                span,
            )),
        };
        let cond = Box::new(self.mk(kind, bool_, span));
        let (check, none) = (Box::new(check), Box::new(self.unit_expr(span)));
        let (then, els) = if holds { (check, none) } else { (none, check) };
        let kind = H::If { cond, then, els };
        let kind = hir::StmtKind::Expr(self.mk(kind, unit, span));
        stmts.push(hir::Stmt { kind, span });
    }

    /// May method `name` refuse the first of `args` for what it is ([`CALLING`], [`SEARCHING`])?
    fn refuses(&self, name: &str, args: &[hir::Expr]) -> bool {
        let first = args.first().map(|a| self.cx.ty.kind(unboxed(a).ty));
        if CALLING.contains(&name) {
            return match first {
                Some(k) => !matches!(k, TyKind::FnPtr { .. } | TyKind::Closure(_)),
                None => name != "sort",
            };
        }
        let plain = |k: &TyKind| {
            matches!(
                k,
                TyKind::Str | TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
            )
        };
        SEARCHING.contains(&name) && first.is_some_and(|k| !plain(k))
    }

    fn checked_first(&mut self, check: hir::Expr, stmts: &mut Vec<hir::Stmt>) {
        self.note_range_fault(&check);
        let span = check.span;
        let kind = hir::StmtKind::Expr(check);
        stmts.push(hir::Stmt { kind, span });
    }
}

/// The arguments, which the call owns.
fn moved(mut args: Vec<hir::Expr>) -> Vec<hir::Expr> {
    for a in &mut args {
        set_place_mode(a, UseMode::Move);
    }
    args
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
