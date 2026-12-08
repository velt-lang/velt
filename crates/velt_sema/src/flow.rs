//! Divergence analysis over HIR ("does control ever fall off the end of this block?").
//! Used for "all paths must return" in non-void functions.
//!
//! A `while (true)` loop with no `break` targeting it diverges; `return`, `break`, `continue` and
//! `never`-typed expressions (`panic`, `process.exit`) diverge.
//!
//! An `await` of a promise that never settles (`await stop()`, `Promise<never>`) ends its path
//! too: the code after it never runs. TypeScript's checks don't take it so (TS2534, TS2355,
//! TS2366, and an `async` arrow's inferred `Promise<never>`), and [`block_ends_tsc`] gives
//! their answer (#4382).

use crate::hir::{Block, Expr, ExprKind, Lit, LocalDef, LocalId, Stmt, StmtKind};
use crate::types::Types;

/// TypeScript's view ([`block_ends_tsc`]), with the function's locals; `None`: Velt's own.
type Tsc<'a> = Option<&'a [LocalDef]>;

pub(crate) fn block_diverges(b: &Block, ty: &Types) -> bool {
    block_ends(b, ty, None)
}

/// [`block_diverges`] as TypeScript's checks see it: an `await` of a promise that never settles
/// doesn't end the path. `locals`: the function's, whose types tell a `catch` whose binding is
/// `never` (nothing in the `try` throws a value): that clause ends as Velt's own reachability
/// says ([`block_diverges`], what the binding's uses give), never more.
pub(crate) fn block_ends_tsc(b: &Block, ty: &Types, locals: &[LocalDef]) -> bool {
    block_ends(b, ty, Some(locals))
}

/// Is the `catch` binding `l` typed `never` (nothing in the `try` throws a value)?
fn never_caught(l: Option<LocalId>, ty: &Types, tsc: Tsc<'_>) -> bool {
    let local = l.zip(tsc).and_then(|(l, ls)| ls.get(l.0 as usize));
    local.is_some_and(|d| d.ty == ty.never)
}

/// Does the `catch` clause `c` (binding `l`) end its path? In TypeScript's view one whose binding
/// is `never` ends exactly where Velt's own reachability says it does (`const m = e.message`
/// reads a `never`), so a written result type accepts no more than Velt does.
fn catch_ends(l: Option<LocalId>, c: &Block, ty: &Types, tsc: Tsc<'_>) -> bool {
    block_ends(c, ty, tsc) || (never_caught(l, ty, tsc) && block_ends(c, ty, None))
}

fn block_ends(b: &Block, ty: &Types, tsc: Tsc<'_>) -> bool {
    b.stmts.iter().any(|s| stmt_diverges(s, ty, tsc))
        || b.value.as_ref().is_some_and(|v| expr_diverges(v, ty, tsc))
}

fn expr_diverges(e: &Expr, ty: &Types, tsc: Tsc<'_>) -> bool {
    if tsc.is_some() {
        // TypeScript ends a path at statements: `throw`, a call of a function giving `never`,
        // and a `switch` (a `Match`) whose every clause ends; never at an `await`, a `?:` or a
        // block whose statements don't end, whatever their type.
        match &e.kind {
            ExprKind::Await(_) | ExprKind::If { .. } => return false,
            ExprKind::Block(b) => return block_ends(b, ty, tsc),
            ExprKind::Match { arms, .. } if e.ty == ty.never => {
                return arms.iter().all(|a| expr_diverges(&a.body, ty, tsc));
            }
            _ => {}
        }
    }
    if e.ty == ty.never {
        return true;
    }
    match &e.kind {
        ExprKind::Block(b) => block_ends(b, ty, tsc),
        _ => false,
    }
}

fn stmt_diverges(s: &Stmt, ty: &Types, tsc: Tsc<'_>) -> bool {
    match &s.kind {
        // A declaration's initializer never ends a path for TypeScript (`const v = fail()`).
        StmtKind::Let { init, .. } => {
            tsc.is_none() && init.as_ref().is_some_and(|e| expr_diverges(e, ty, tsc))
        }
        StmtKind::LetPat { init, .. } => tsc.is_none() && expr_diverges(init, ty, tsc),
        StmtKind::Expr(e) => expr_diverges(e, ty, tsc),
        StmtKind::Return(_) | StmtKind::Break(_) | StmtKind::Continue(_) => true,
        StmtKind::Try {
            body,
            catch,
            finally,
        } => {
            finally.as_ref().is_some_and(|f| block_ends(f, ty, tsc))
                || (block_ends(body, ty, tsc)
                    && catch
                        .as_ref()
                        .is_none_or(|(l, c)| catch_ends(*l, c, ty, tsc)))
        }
        StmtKind::If { cond, then, els } => {
            expr_diverges(cond, ty, tsc)
                || (block_ends(then, ty, tsc)
                    && els.as_ref().is_some_and(|b| block_ends(b, ty, tsc)))
        }
        StmtKind::While {
            label,
            cond,
            body,
            step,
        } => {
            if expr_diverges(cond, ty, tsc) {
                return true;
            }
            let always = matches!(cond.kind, ExprKind::Lit(Lit::Bool(true)));
            always
                && !breaks_reached(body, label.as_deref(), ty, tsc)
                && !step
                    .as_ref()
                    .is_some_and(|s| expr_breaks_to(s, label.as_deref(), 0))
        }
        StmtKind::ForOf { iter, .. } => expr_diverges(iter, ty, tsc),
        StmtKind::Block(b) => block_ends(b, ty, tsc),
    }
}

/// Does the body `b` of the loop labelled `label` reach a `break` that exits it? Its statements
/// after one that ends the path never run, so a `break` among them doesn't count:
/// `do { fail(); } while (k > 0);` (`while (true) { { fail(); } if (!(k > 0)) break; }`) never
/// ends, as TypeScript sees it (#4442).
fn breaks_reached(b: &Block, label: Option<&str>, ty: &Types, tsc: Tsc<'_>) -> bool {
    for s in &b.stmts {
        if stmt_breaks_to(s, label, 0) {
            return true;
        }
        if stmt_diverges(s, ty, tsc) {
            return false;
        }
    }
    b.value
        .as_ref()
        .is_some_and(|v| expr_breaks_to(v, label, 0))
}

/// Does `b` contain a `break` that exits the loop labelled `label` (`depth` = loops nested
/// between here and that loop)?
fn block_breaks_to(b: &Block, label: Option<&str>, depth: u32) -> bool {
    b.stmts.iter().any(|s| stmt_breaks_to(s, label, depth))
        || b.value
            .as_ref()
            .is_some_and(|v| expr_breaks_to(v, label, depth))
}

fn stmt_breaks_to(s: &Stmt, label: Option<&str>, depth: u32) -> bool {
    match &s.kind {
        StmtKind::Break(None) => depth == 0,
        StmtKind::Break(Some(l)) => label == Some(l.as_str()),
        StmtKind::If { cond, then, els } => {
            expr_breaks_to(cond, label, depth)
                || block_breaks_to(then, label, depth)
                || els
                    .as_ref()
                    .is_some_and(|b| block_breaks_to(b, label, depth))
        }
        StmtKind::While {
            cond, body, step, ..
        } => {
            expr_breaks_to(cond, label, depth)
                || block_breaks_to(body, label, depth + 1)
                || step
                    .as_ref()
                    .is_some_and(|e| expr_breaks_to(e, label, depth + 1))
        }
        StmtKind::ForOf { body, .. } => block_breaks_to(body, label, depth + 1),
        StmtKind::Block(b) => block_breaks_to(b, label, depth),
        StmtKind::Try {
            body,
            catch,
            finally,
        } => {
            block_breaks_to(body, label, depth)
                || catch
                    .as_ref()
                    .is_some_and(|(_, c)| block_breaks_to(c, label, depth))
                || finally
                    .as_ref()
                    .is_some_and(|f| block_breaks_to(f, label, depth))
        }
        StmtKind::Let { init: Some(e), .. } | StmtKind::Expr(e) | StmtKind::Return(Some(e)) => {
            expr_breaks_to(e, label, depth)
        }
        _ => false,
    }
}

/// Breaks can only hide inside block-valued expressions (incl. `match` arms).
fn expr_breaks_to(e: &Expr, label: Option<&str>, depth: u32) -> bool {
    match &e.kind {
        ExprKind::Block(b) => block_breaks_to(b, label, depth),
        ExprKind::Match { arms, .. } => arms.iter().any(|a| expr_breaks_to(&a.body, label, depth)),
        ExprKind::If { cond, then, els } => {
            expr_breaks_to(cond, label, depth)
                || expr_breaks_to(then, label, depth)
                || expr_breaks_to(els, label, depth)
        }
        _ => false,
    }
}
