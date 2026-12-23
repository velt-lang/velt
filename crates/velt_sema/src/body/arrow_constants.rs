//! Module constants holding arrows that call each other (#5932):
//!
//! ```ts
//! const isEven = (n: number): boolean => (n === 0 ? true : isOdd(n - 1));
//! const isOdd = (n: number): boolean => (n === 0 ? false : isEven(n - 1));
//! ```
//!
//! A constant without a written type has its initializer's, which is known once the initializer is
//! checked. While `isEven`'s is, `isOdd`'s is checked too, and reads `isEven` before its type is
//! known. An arrow whose parameters and result are all written says its type itself: the read gets
//! it, and `isEven` is checked again as a constant with that type written.
//!
//! Where only another constant on the way has such an arrow (`const f = () => g(1)`, `const g =
//! (n: number): number => … f() …`), `f` is checked again, and reads `g`'s type without its body
//! being checked, which waits for its turn. Where none has, the read is an error, as in TypeScript;
//! it is kept also when the read was made in a check on trial.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::DefId;
use crate::resolve::TyEnv;

/// What was found of a module constant that a function value in its initializer reads through other
/// constants, while the initializer is being checked.
#[derive(Clone)]
pub(crate) enum Cycle {
    /// Its arrow says its type.
    Typed,
    /// Another constant on the way has an arrow that says its type: it is checked again.
    Again,
    /// It needs a written type: the error.
    Untyped(Diagnostic),
}

/// The type of arrow `e` as written: `(n: number) => boolean` for `(n: number): boolean => …`.
pub(super) fn written_type(e: &ast::Expr) -> Option<ast::TypeExpr> {
    let ast::ExprKind::Arrow {
        type_params,
        params,
        ret: Some(ret),
        throws,
        ..
    } = &e.kind
    else {
        return match &e.kind {
            ast::ExprKind::Paren(x) => written_type(x),
            _ => None,
        };
    };
    let plain = |p: &ast::ArrowParam| p.optional || p.rest || p.default.is_none();
    if !type_params.is_empty() || !params.iter().all(plain) {
        return None;
    }
    let tys: Vec<ast::TypeExpr> = (params.iter())
        .map(|p| p.ty.clone())
        .collect::<Option<_>>()?;
    Some(ast::TypeExpr {
        kind: ast::TypeExprKind::Function {
            params: tys,
            ret: Box::new(ret.clone()),
            throws: throws.clone().map(Box::new),
            rest: params.last().is_some_and(|p| p.rest),
        },
        span: Span {
            hi: ret.span.hi,
            ..e.span
        },
    })
}

/// Constant `d`, whose initializer is being checked, is read by it before its type is known: do
/// arrows say the types of `d`, or of other constants between it and the read? The read has a type
/// then, or `d` is checked again ([`Cycle::Again`]).
pub(super) fn typed_cycle(cx: &mut Ctx, d: DefId) -> bool {
    let from = cx.const_chain.iter().position(|&c| c == d).unwrap_or(0);
    let mut typed = false;
    for c in cx.const_chain[from..].to_vec() {
        let known = matches!(cx.const_cycles.get(&c), Some(Cycle::Typed));
        typed |= known || own_type(cx, c);
    }
    if typed && !matches!(cx.const_cycles.get(&d), Some(Cycle::Typed)) {
        cx.const_cycles.insert(d, Cycle::Again);
    }
    typed
}

/// Is `d`, a constant not checked yet that another one's initializer reads, one whose type its
/// arrow says ([`typed_cycle`])? Its initializer is checked in its turn.
pub(super) fn known_unchecked(cx: &Ctx, d: DefId) -> bool {
    !cx.const_chain.is_empty()
        && matches!(cx.const_cycles.get(&d), Some(Cycle::Typed))
        && (cx.global(d)).is_some_and(|g| g.state == BodyState::Unchecked)
}

/// Gives constant `d` the type its arrow says, if it does. It is kept in the module state, as a
/// constant a function value of its own initializer reads is.
fn own_type(cx: &mut Ctx, d: DefId) -> bool {
    let Some(g) = cx.global(d).filter(|g| !g.mutable && g.src.ann.is_none()) else {
        return false;
    };
    let (module, Some(written)) = (g.module, g.src.init.and_then(written_type)) else {
        return false;
    };
    let diags = cx.diags.len();
    let t = cx.resolve_type(&written, &TyEnv::new(module, &[]));
    let clean = cx.diags.len() == diags;
    cx.diags.truncate(diags);
    if !clean || cx.ty.has_error(t) {
        return false;
    }
    if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
        g.ty = t;
        g.stored = true;
    }
    cx.const_cycles.insert(d, Cycle::Typed);
    true
}
