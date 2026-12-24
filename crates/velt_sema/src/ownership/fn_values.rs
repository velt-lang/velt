//! Function values that outlive a call. A closure literal passed directly as an argument is
//! non-escaping: it captures by reference and its environment lives in the caller's frame
//! (https://veltlang.com/docs/reference/functions/ "Captures"), so the callee's parameter must never be kept past the call.
//! - A function-typed parameter that the body stores, returns, captures in an escaping closure,
//!   copies (`.clone()`) or passes to an async call is inferred as owned (`super::infer`), and
//!   a closure literal passed to an owned parameter becomes escaping ([`escape_closure`]): it
//!   captures by value and owns a heap environment.
//! - Where a parameter cannot become owned (closures and overridden or interface methods have a
//!   fixed ABI), keeping a copy of a borrowed function value is an error
//!   ([`borrowed_fn_copy`]); moving it is already one (`super::validate`).

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::hir::{
    Block, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, PassMode, Stmt, StmtKind, TyId, TyKind,
    UseMode,
};

/// Is `t` a function value (`(..) => T`, or one that may be null)?
pub(crate) fn is_fn(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
        TyKind::Option(inner, _) => matches!(cx.ty.kind(*inner), TyKind::FnPtr { .. }),
        _ => false,
    }
}

/// Is `t` a function value, or a union (or one with nothing) that may be one?
pub(super) fn holds_fn(cx: &mut Ctx, t: TyId) -> bool {
    if is_fn(cx, t) {
        return true;
    }
    let core = cx.ty.core(t).unwrap_or(t);
    let members = cx.union_members(core).unwrap_or_default();
    members.into_iter().any(|m| is_fn(cx, m))
}

/// A closure literal passed to a param that takes ownership outlives the call: it becomes
/// escaping, so it captures by value instead of pointing into the caller's frame. Returns
/// whether its capture modes changed.
pub(super) fn escape_closure(cx: &mut Ctx, def: DefId) -> bool {
    if cx.fn_info(def).escaping {
        return false;
    }
    cx.fn_info_mut(def).escaping = true;
    let Some(Def::Fn(mut f)) = cx.defs[def.0 as usize].take() else {
        return true;
    };
    for k in 0..f.captures.len() {
        let inner = f.captures[k].inner;
        let copy = cx.is_copy(f.body.locals[inner.0 as usize].ty);
        let mode = match f.captures[k].mode {
            PassMode::Borrow if copy => PassMode::Copy,
            PassMode::Borrow | PassMode::BorrowMut => PassMode::Owned,
            m => m,
        };
        f.captures[k].mode = mode;
        f.params[k].mode = mode;
    }
    cx.defs[def.0 as usize] = Some(Def::Fn(f));
    true
}

/// Every closure literal the function value `e` is made of: the literal itself, one in a branch,
/// or one a conversion holds (`{ const f = (…) => …; (p…) => f(p…) }`, an arrow converted to the
/// parameter's function type, sema's `adapt_fn`, `wrap` and `unwrapping_adapter`). What a
/// conversion's wrapper looks like is not asked: whatever it holds lives as long as it does, so
/// where the callee keeps the value, all of them must own their captures, or they would point
/// into a frame that is gone (#2327, #5596). The arguments of a call in `e` are that call's.
pub(in crate::ownership) fn made_of(e: &Expr) -> Vec<DefId> {
    let mut out = vec![];
    add_made_of(e, &mut out);
    out
}

fn add_made_of(e: &Expr, out: &mut Vec<DefId>) {
    match &e.kind {
        E::Closure(def) => out.push(*def),
        E::Upcast(x) | E::Downcast(x) | E::WrapSome(x) | E::UnwrapSome(x, _) | E::Cast(x) => {
            add_made_of(x, out)
        }
        E::Block(b) => {
            for s in &b.stmts {
                if let StmtKind::Let { init: Some(x), .. } = &s.kind {
                    add_made_of(x, out);
                }
            }
            if let Some(v) = &b.value {
                add_made_of(v, out);
            }
        }
        E::If { then, els, .. } => {
            add_made_of(then, out);
            add_made_of(els, out);
        }
        E::Match { arms, .. } => arms.iter().for_each(|a| add_made_of(&a.body, out)),
        _ => {}
    }
}

/// The function a conversion's block `b` holds and its wrapper calls ([`made_of`]): a block that
/// binds one function and gives another is a conversion of it, whatever the wrapper looks like.
pub(super) fn converted<'e>(cx: &Ctx, b: &'e Block) -> Option<&'e Expr> {
    let gives = b.value.as_deref().is_some_and(|v| is_fn(cx, v.ty));
    match b.stmts.as_slice() {
        [Stmt {
            kind: StmtKind::Let {
                init: Some(init), ..
            },
            ..
        }] if gives && is_fn(cx, init.ty) => Some(init),
        _ => None,
    }
}

/// The borrowed function-typed parameters and captures of `f` (body of `d`): closures that may
/// live in a caller's frame, which `f` must not keep (see [`borrowed_fn_copy`]).
pub(super) fn borrowed_fn_locals(cx: &Ctx, d: DefId, f: &FnDef) -> FxHashSet<LocalId> {
    let info = cx.fn_info(d);
    (0..f.body.locals.len())
        .map(|i| LocalId(i as u32))
        .filter(|&l| {
            let e = Expr {
                kind: E::Local(l, UseMode::Copy),
                ty: f.body.locals[l.0 as usize].ty,
                span: Span::default(),
            };
            borrowed_fn_copy(cx, d, f, &info.local_kinds, info.keeps_fn_params, &e).is_some()
        })
        .collect()
}

/// The error for keeping a copy of `e` (an explicit `.clone()` or an async-call argument), if
/// `e` is a borrowed function-typed parameter or capture of `f`: the closure behind it may live
/// in a caller's frame. Not when the variable comes from a local or, once the program keeps
/// such parameters, from a parameter that only ever holds a closure with its own environment
/// (`super::kept_fns`): the copy is then a share.
pub(super) fn borrowed_fn_copy(
    cx: &Ctx,
    d: DefId,
    f: &FnDef,
    kinds: &[LocalKind],
    keeps_fn_params: bool,
    e: &Expr,
) -> Option<Diagnostic> {
    let E::Local(l, _) = e.kind else {
        return None;
    };
    if !is_fn(cx, e.ty) {
        return None;
    }
    if keeps_fn_params && matches!(kinds.get(l.0 as usize), Some(LocalKind::Param)) {
        return None;
    }
    let fn_local = matches!(
        kinds.get(l.0 as usize),
        Some(LocalKind::Param | LocalKind::Capture)
    );
    if fn_local && super::kept_fns::sharable(cx, d, f, l) {
        return None;
    }
    let name = &f.body.locals[l.0 as usize].name;
    let borrowed = |m: PassMode| matches!(m, PassMode::Borrow | PassMode::BorrowMut);
    match kinds.get(l.0 as usize) {
        Some(LocalKind::Param) if param_mode(f, l).is_some_and(borrowed) => Some(
            Diagnostic::error(
                format!("cannot keep a copy of `{name}`, a borrowed function parameter"),
                e.span,
            )
            .with_note(format!(
                "a closure passed as `{name}` may point into its caller's variables, which are gone after the call; parameters of closures and of overridden or interface methods are always borrowed: call `{name}` here instead, or pass it to a named function that stores it (which then owns the closure)"
            )),
        ),
        Some(LocalKind::Capture) if capture_mode(f, l).is_some_and(borrowed) => Some(
            Diagnostic::error(
                format!("cannot keep a copy of captured function `{name}`"),
                e.span,
            )
            .with_note(format!(
                "`{name}` may be a borrowed closure that points into another function's variables; call it here instead, or keep the function where it is declared"
            )),
        ),
        _ => None,
    }
}

fn param_mode(f: &FnDef, l: LocalId) -> Option<PassMode> {
    f.params.iter().find(|p| p.local == l).map(|p| p.mode)
}

fn capture_mode(f: &FnDef, l: LocalId) -> Option<PassMode> {
    f.captures.iter().find(|c| c.inner == l).map(|c| c.mode)
}
